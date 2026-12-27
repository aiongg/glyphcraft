//! Interpolated layers and static instance fonts (M9.4).
//!
//! Rows: `masters.metricsInterpolate`, `masters.originAutomaticForStatic`,
//! `instances.multiAxisCoordinates`, `instances.parametersStaticOnly`,
//! `alternateLayer.staticExport`, `fontInfo.customParameters.masterInterpolation`,
//! `fontInfo.stems.interpolateByName`, `fontInfo.instance.extrapolation`, `fontInfo.fontType`,
//! `instance.manualInterpolation`, `instance.instanceInterpolations`,
//! `compile.instanceInterpolation`, `compile.instanceLayoutInterpolation` (kerning),
//! `compile.kernGroupReconciliation`, `intermediateLayer.sparseInExport` (static half),
//! parameters `Local Interpolation`, `InterpolationWeightY`, `hoi.appliesToAllExports` (static
//! half).
//!
//! The kerning of an instance ([`interpolate_kerning`]) follows fontMath's kerning math
//! (mathKerning.py, MIT License, https://github.com/robotools/fontMath): the group fallback for
//! a pair a master lacks and the cleanup of pairs that come out zero.
//!
//! Contract:
//! - [`interpolate_layer`] interpolates paths, component transforms, anchors, the width,
//!   smart-component values, and guides, numeric hints and annotations where they match
//!   ([`combine_extras`]) at an internal location, through the glyph's own sub-model (its
//!   sources, without missing masters), switching alternate layers by inclusive ranges. The
//!   sources must be compatible ([`crate::compat`]); otherwise [`InterpError::Incompatible`].
//! - [`instance_font`] returns a copy of the font with a single master at the instance's location:
//!   every glyph's layer, the metrics, stems by name, number values, kerning (groups reconciled
//!   across masters) and the parameters present on every master, interpolated. Manual master
//!   weights, Local Interpolation and InterpolationWeightY apply. `compile` resolves that master
//!   as it resolves any other; `Font::resolve` keeps refusing instances between masters, so the
//!   model does not depend on this crate.
//! - Static instances outside the axis ranges extrapolate (`docs/plans/M9.md` § 7 question 6,
//!   decided: the handbook's rule) when [`InterpOptions::extrapolate`] is on; off, they are
//!   refused with [`InterpError::OutsideDesignspace`].
//! - At a master's location the master's own values come out unchanged (a weight of one is a
//!   copy, and [`values_master`] is that master), so an instance at a master differs from the
//!   master only where an alternate layer applies there or the instance has weights or a location
//!   of its own. In a source of the UFO family it also keeps what is no number from the origin.
//! - A glyph whose sources cannot interpolate fails the instance when it exports; one that does
//!   not export keeps the layer of its heaviest source, or its origin master's layer when its
//!   sources cannot be read, with a note ([`instance_font_with_notes`]). Only the sources with a
//!   weight at the location have to be compatible.
//! - [`instance_font_with_stand_ins`] draws every glyph that cannot interpolate that way, whether
//!   it exports or not, and lists it with its error, for a caller that then finds out whether the
//!   glyph reaches the font it writes (Export, Keep and Remove Glyphs apply after interpolation).
//! - Manual master weights apply to the masters a glyph has: the weights of masters it lacks go
//!   to the others in proportion, so a sparse glyph keeps its size.
//! - Nodes with higher-order interpolation curves follow them inside their span ([`crate::hoi`],
//!   `hoi.appliesToAllExports`, static half) when [`InterpOptions::hoi`] is on, as it is for
//!   static instances, the preview and `interpolation.interpolateGlyph`; the interpolated layer
//!   then keeps no curves. The variable compile's probes at intermediate locations turn it off.
//!   A glyph without curves interpolates exactly as without this step.
//! - Stroke widths, heights, positions and node widths interpolate too (`stroke.rs`).
//! - A failure changes nothing and leaves the input untouched.
//! - A UFO or designspace source's instance also gets the font information fontmake's instancer
//!   gives it ([`ufo_instance_info`]): every number of the font information interpolated, as
//!   fontMath's `MathInfo` does, and the names of one style left out.
//! - A designspace rule that holds swaps two glyphs' drawings and renames them in kerning pairs
//!   and groups. An instance on a source other than the origin takes that source's OpenType
//!   class map ([`source_categories`]).

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_geom::parallel;
use glyphcraft_geom::variation::{VariationError, VariationModel};
use glyphcraft_model::link::{LINK_WITH_FIRST_MASTER, LINK_WITH_MASTER, metrics_source, with_linked_metrics};
use glyphcraft_model::master_lists::is_list_part;
use glyphcraft_model::param_names::{STYLE_FLAGS, by_name, catalogue_name};
use glyphcraft_model::plist::{Array, Dict, Number, Value};
use glyphcraft_model::{
    Anchor, Family, Font, Glyph, GlyphTable, HINT_LISTS, KernContext, KernFirst, KernPattern, KernTable, Kerning, Layer, Master, MasterKerning,
    MetricId, NumberId, Param, Params, Path, Shape, StemId, Transform, blue_values, hint_list, replaces_as_written, ufo_classes, ufo_kept,
};

use crate::InterpError;
use crate::astray::{self, AstrayPath};
use crate::compat::{self, MasterPairs};
use crate::designspace::{Designspace, Location, NormLocation, Placement, same};
use crate::doc_rules::DocRules;
use crate::hoi;
use crate::kern_groups::KernGroups;
use crate::regions;
use crate::sources::{GlyphSources, Source};
use crate::stroke;
use crate::{MAX_CACHED_MODELS, MAX_COORDINATE, MAX_GLYPHS, MAX_KERN_PAIRS, MAX_LAYER_NUMBERS};

/// The most glyphs one note of the export report names.
const MAX_NAMED_GLYPHS: usize = 20;

/// Which variation model static instances use (the Font Type setting). Both kinds give the same
/// result, since no source says how the reference's differ (the guess on `fontInfo.fontType`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ModelKind {
    /// The model anchored at the origin master, as variable fonts use it.
    #[default]
    Default,
    /// The variable font's model, with intermediate regions exactly as the font file holds them.
    Variable,
}

/// How an instance is interpolated.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InterpOptions {
    /// Locations beyond the masters extrapolate; off, they are refused.
    pub extrapolate: bool,
    pub model: ModelKind,
    /// The InterpolationWeightY parameter: a separate weight-axis value for vertical coordinates.
    pub weight_y: Option<f64>,
    /// Nodes follow their higher-order interpolation curves ([`crate::hoi`]); off, every node
    /// moves in a straight line and keeps the curves its layer had.
    pub hoi: bool,
    /// The model is anchored at the font's origin even where that master cannot span the axes
    /// ([`Designspace::for_static`] picks another one): a source of a variable font must come from
    /// the variable font's own model.
    pub keep_origin: bool,
    /// Interpolated kerning is rounded to whole units, as fontmake rounds an instance's.
    pub round_kerning: bool,
}

impl Default for InterpOptions {
    fn default() -> Self {
        Self { extrapolate: true, model: ModelKind::Default, weight_y: None, hoi: true, keep_origin: false, round_kerning: true }
    }
}

/// A weight below this, in size, counts as zero, and one this close to 1 as one.
const WEIGHT_EPSILON: f64 = 1e-12;

const WEIGHT_Y: &str = "InterpolationWeightY";
const LOCAL_INTERPOLATION: &str = "Local Interpolation";
/// Master parameters that name another master; the instance font has one master, whose widths and
/// kerning already follow them.
const MASTER_LINKS: [&str; 2] = [LINK_WITH_MASTER, LINK_WITH_FIRST_MASTER];
pub(crate) const UFO_GROUPS: &str = "groups.plist";
const UFO_LIB: &str = "lib.plist";

/// A parameter value read as a number: a number, or text that is one.
fn param_number(value: &Value) -> Option<f64> {
    let v = match value {
        Value::Number(n) => n.value().as_f64(),
        Value::String(s) => s.as_str().trim().parse::<f64>().ok()?,
        _ => return None,
    };
    (v.is_finite() && v.abs() <= MAX_COORDINATE).then_some(v)
}

/// The options the instance at `instance` asks for through its parameters and the font's.
pub fn options_for(font: &Font, instance: usize) -> Result<InterpOptions, InterpError> {
    let inst = font.instances.get(instance).ok_or(InterpError::UnknownInstance(instance))?;
    let model = match font.info.settings.font_type.as_deref() {
        Some("variable") => ModelKind::Variable,
        _ => ModelKind::Default,
    };
    let weight_y = match inst.params.0.iter().find(|p| !p.disabled && p.name == WEIGHT_Y) {
        Some(p) => {
            Some(param_number(&p.value).ok_or_else(|| InterpError::BadParameter { name: WEIGHT_Y.into(), reason: "it is not a number".into() })?)
        }
        None => None,
    };
    Ok(InterpOptions { model, weight_y, ..InterpOptions::default() })
}

/// Whether static instance `instance` sets something only interpolation applies: manual master
/// weights, InterpolationWeightY, or Local Interpolation (on the instance or the font). Such an
/// instance goes through [`instance_font`] even at a master's location.
pub fn adjusts_interpolation(font: &Font, instance: usize) -> bool {
    let Some(inst) = font.instances.get(instance) else { return false };
    let named = |p: &glyphcraft_model::Param, names: &[&str]| !p.disabled && names.contains(&p.name.as_str());
    (inst.manual_interpolation && !inst.interpolation.is_empty())
        || inst.params.0.iter().any(|p| named(p, &[WEIGHT_Y, LOCAL_INTERPOLATION]))
        || font.info.params.0.iter().any(|p| named(p, &[LOCAL_INTERPOLATION]))
}

/// The weight of each master (by id, in the designspace's order) at `location`, through the
/// variation model of the masters.
pub fn master_weights(designspace: &Designspace, location: &Location, options: &InterpOptions) -> Result<Vec<(String, f64)>, InterpError> {
    master_weights_cached(designspace, location, options, &mut ModelCache::new())
}

/// The weight of each master for what a static instance at `location` takes from them: the ones `style`, the instance that
/// stands there, states itself, as [`instance_font`] takes them, else [`master_weights`].
pub fn style_weights(
    designspace: &Designspace,
    style: Option<&glyphcraft_model::Instance>,
    location: &Location,
    options: &InterpOptions,
) -> Result<Vec<(String, f64)>, InterpError> {
    match style.and_then(manual_weights) {
        Some(manual) => Ok(stated_weights(designspace, &manual)),
        None => master_weights(designspace, location, options),
    }
}

/// [`master_weights`] for the values the masters have beside their glyphs: metrics, font information
/// and kerning. A master that gives only its glyphs ([`Font::gives_only_glyphs`]) has weight 0 and does
/// not shape the others' weights.
fn bound_weights(
    font: &Font,
    designspace: &Designspace,
    location: &Location,
    options: &InterpOptions,
    cache: &mut ModelCache,
) -> Result<Vec<(String, f64)>, InterpError> {
    let only_glyphs = |id: &str| font.masters.iter().any(|m| m.id == id && font.gives_only_glyphs(m));
    let bound: Vec<bool> = designspace.masters().iter().map(|m| !only_glyphs(&m.id)).collect();
    // The model needs the master it starts from.
    let starts = designspace.origin().is_some_and(|o| !only_glyphs(&o.id));
    if !starts || bound.iter().all(|b| *b) {
        return master_weights_cached(designspace, location, options, cache);
    }
    if beyond_masters(designspace, location) && !options.extrapolate {
        return Err(InterpError::OutsideDesignspace { what: "the location".into() });
    }
    let masters = || designspace.masters().iter().zip(&bound);
    let sources = || masters().filter(|(_, b)| **b).map(|(m, _)| &m.location);
    let space = designspace.model_space(sources());
    let locations = sources().map(|l| space.at(l)).collect::<Result<Vec<_>, _>>()?;
    let model = cache.get(&locations, options.extrapolate)?;
    let at = space.at(location)?;
    let mut scalars = clean(model.master_scalars(&at.0)).into_iter();
    Ok(masters().map(|(m, b)| (m.id.clone(), if *b { scalars.next().unwrap_or(0.0) } else { 0.0 })).collect())
}

fn master_weights_cached(
    designspace: &Designspace,
    location: &Location,
    options: &InterpOptions,
    cache: &mut ModelCache,
) -> Result<Vec<(String, f64)>, InterpError> {
    if beyond_masters(designspace, location) && !options.extrapolate {
        return Err(InterpError::OutsideDesignspace { what: "the location".into() });
    }
    let space = designspace.model_space(designspace.masters().iter().map(|m| &m.location));
    let locations = designspace.masters().iter().map(|m| space.at(&m.location)).collect::<Result<Vec<_>, _>>()?;
    let model = cache.get(&locations, options.extrapolate)?;
    let at = space.at(location)?;
    Ok(designspace.masters().iter().map(|m| m.id.clone()).zip(clean(model.master_scalars(&at.0))).collect())
}

/// Scalars with rounding noise (a weight of 1e-16 where the model means zero) set to zero.
fn clean(mut scalars: Vec<f64>) -> Vec<f64> {
    scalars.iter_mut().filter(|w| w.abs() <= WEIGHT_EPSILON).for_each(|w| *w = 0.0);
    scalars
}

/// The layer of `sources`' glyph at `location`, interpolated; its id and master are the origin
/// master's.
pub fn interpolate_layer(font: &Font, sources: &GlyphSources, location: &Location, options: &InterpOptions) -> Result<Layer, InterpError> {
    let (designspace, declared) = static_designspace(font, sources, location)?;
    let layer = match regions::in_sub_space(font, sources, location)? {
        Some((_, sources, location)) => interpolate_layer_in(font, &designspace, &sources, &location, options),
        None => interpolate_layer_in(font, &designspace, sources, location, options),
    }?;
    Ok(match declared {
        Some(origin) => as_master_layer(layer, &origin),
        None => layer,
    })
}

/// [`Designspace::for_static`] for the glyph of `sources` (in the axes of the whole font): a glyph
/// without a source at the master it anchors the model at, but with one at the declared origin,
/// interpolates from the declared origin.
fn static_designspace(font: &Font, sources: &GlyphSources, location: &Location) -> Result<(Designspace, Option<String>), InterpError> {
    let (anchored, declared) = Designspace::for_static(font, &location.0)?;
    let drawn_at = |id: &str| sources.main.iter().any(|s| s.is_master && s.master == id);
    let from_declared = declared.as_deref().is_some_and(drawn_at) && !anchored.origin().is_some_and(|m| drawn_at(&m.id));
    if from_declared { Ok((Designspace::for_discrete(font, &location.0)?, None)) } else { Ok((anchored, declared)) }
}

/// [`interpolate_layer`] in `designspace` (`sources` and `location` are in its axes): a variable
/// font setting's, for one.
pub fn interpolate_layer_in(
    font: &Font,
    designspace: &Designspace,
    sources: &GlyphSources,
    location: &Location,
    options: &InterpOptions,
) -> Result<Layer, InterpError> {
    let origin = designspace.origin().map(|m| m.id.clone()).ok_or_else(|| InterpError::BadMasterSetup("the font has no masters".into()))?;
    let glyph = font.glyph(&sources.glyph).ok_or_else(|| InterpError::UnknownGlyph(sources.glyph.clone()))?;
    let at = At { x: location.clone(), y: y_location(designspace, location, options) };
    let mut cache = ModelCache::new();
    let (layers, locations, weights) = glyph_inputs(designspace, glyph, sources, &at, None, options, &mut cache)?;
    let filled = with_smart_defaults(font, with_vertical_defaults(font, linked(font, glyph, &layers)));
    let filled: Vec<&Layer> = filled.iter().map(|l| l.as_ref()).collect();
    match combine(&filled, &weights, false, &mut stroke::Issues::default())? {
        Some(mut layer) => {
            if options.hoi {
                apply_hoi(designspace, &layers, &locations, &weights, &mut layer)?;
            }
            Ok(as_master_layer(layer, &origin))
        }
        None => Err(incompatible(font, sources)),
    }
}

/// The weight of each source `sources`' glyph interpolates from at `location`, by layer id. The
/// weights sum to 1; a source alternate layers replace there, and an empty layer the
/// interpolation skips, have no entry.
pub fn source_weights(font: &Font, sources: &GlyphSources, location: &Location, options: &InterpOptions) -> Result<Vec<(String, f64)>, InterpError> {
    let (designspace, _) = static_designspace(font, sources, location)?;
    let (sources, location) = match regions::in_sub_space(font, sources, location)? {
        Some((_, sources, location)) => (sources, location),
        None => (sources.clone(), location.clone()),
    };
    let sources = &sources;
    let glyph = font.glyph(&sources.glyph).ok_or_else(|| InterpError::UnknownGlyph(sources.glyph.clone()))?;
    let at = At { x: location, y: None };
    let (layers, _, weights) = glyph_inputs(&designspace, glyph, sources, &at, None, options, &mut ModelCache::new())?;
    Ok(layers.iter().map(|l| l.id.clone()).zip(weights.x).collect())
}

/// The layer of `sources`' glyph at `location` from what is drawn of it, and the weight of each source, by layer id. As
/// [`interpolate_layer`], but a source without an outline has no say while another has one, and a glyph that is not drawn
/// at the origin is interpolated from the drawings it has. On an axis where all of those lie at one place they stand for
/// every place, so a single drawing gives a copy of itself.
pub fn interpolate_drawn(
    font: &Font,
    sources: &GlyphSources,
    location: &Location,
    options: &InterpOptions,
) -> Result<(Layer, Vec<(String, f64)>), InterpError> {
    let glyph = font.glyph(&sources.glyph).ok_or_else(|| InterpError::UnknownGlyph(sources.glyph.clone()))?;
    let drawn = drawn_sources(glyph, sources);
    match interpolate_layer(font, &drawn, location, options) {
        Ok(layer) => return Ok((layer, source_weights(font, &drawn, location, options)?)),
        Err(InterpError::Variation(VariationError::NoDefault)) => {}
        Err(e) => return Err(e),
    }
    let mut location = location.clone();
    for (i, slot) in location.0.iter_mut().enumerate() {
        let mut places = drawn.main.iter().filter_map(|s| s.location.0.get(i).copied());
        if let Some(first) = places.next()
            && places.all(|v| same(v, first))
        {
            *slot = first;
        }
    }
    let (designspace, drawn, location) = match regions::in_sub_space(font, &drawn, &location)? {
        Some(part) => part,
        None => (Designspace::new(font)?, drawn, location),
    };
    let designspace = designspace.spanned_by(drawn.main.iter().map(|s| (s.master.as_str(), &s.location)));
    let layer = interpolate_layer_in(font, &designspace, &drawn, &location, options)?;
    let (layers, _, weights) = glyph_inputs(&designspace, glyph, &drawn, &At { x: location, y: None }, None, options, &mut ModelCache::new())?;
    Ok((layer, layers.iter().map(|l| l.id.clone()).zip(weights.x).collect()))
}

/// Whether `layer` holds an outline or a component; an image is only something to draw over.
pub fn is_drawn(layer: &Layer) -> bool {
    layer.shapes.iter().any(|s| !matches!(s, Shape::Image(_)))
}

/// `sources` without those that are not drawn, in each list that has one that is.
fn drawn_sources(glyph: &Glyph, sources: &GlyphSources) -> GlyphSources {
    let drawn = |s: &&Source| glyph.layers.iter().any(|l| l.id == s.layer_id && is_drawn(l));
    let keep = |list: &mut Vec<Source>| {
        let some: Vec<Source> = list.iter().filter(drawn).cloned().collect();
        if !some.is_empty() {
            *list = some;
        }
    };
    let mut out = sources.clone();
    keep(&mut out.main);
    out.alternates.iter_mut().for_each(|set| keep(&mut set.sources));
    out
}

/// Where the glyphs of an instance interpolate: a designspace and the instance's place in it.
struct Space<'f> {
    designspace: Designspace,
    location: Location,
    at: At,
    /// The glyphs Local Interpolation names, and their location.
    local: Option<(HashSet<&'f str>, Location)>,
}

impl<'f> Space<'f> {
    fn new(
        font: &'f Font,
        instance: usize,
        inst: &'f glyphcraft_model::Instance,
        designspace: Designspace,
        options: &InterpOptions,
    ) -> Result<Self, InterpError> {
        let location = designspace.instance_location(font, instance)?;
        let at = At { x: location.clone(), y: y_location(&designspace, &location, options) };
        let local = local_interpolation(font, &designspace, inst, &location)?;
        Ok(Self { designspace, location, at, local })
    }

    /// Where the glyph `name` is interpolated.
    fn at(&self, name: &str) -> At {
        match &self.local {
            Some((names, local_at)) if names.contains(name) => {
                At { x: local_at.clone(), y: local_at_y(&self.designspace, local_at, &self.location, &self.at) }
            }
            _ => self.at.clone(),
        }
    }
}

/// What one glyph of an instance came to.
struct Built {
    /// `None`: the instance leaves it out.
    glyph: Option<Arc<Glyph>>,
    notes: Vec<String>,
    issues: stroke::Issues,
    /// Why the glyph has a stand-in layer ([`StandIn`]).
    failed: Option<InterpError>,
}

/// A glyph of an instance font that could not be interpolated: its drawing is a layer of one source
/// ([`instance_font_with_stand_ins`]).
#[derive(Debug, PartialEq)]
pub struct StandIn {
    /// The glyph of the instance font that holds the drawing: the name after a designspace's rules
    /// swapped glyphs.
    pub glyph: String,
    /// The glyph of the source font that could not be interpolated: its name before the swaps.
    pub source: String,
    pub error: InterpError,
}

/// The paths that go astray on the way to the instance at `instance`, in glyph order: those of the
/// glyphs it blends from drawings that fit each other badly ([`crate::astray`]). Every glyph is
/// looked at, whatever its export flag. A glyph that cannot be interpolated has none.
pub fn astray_paths(font: &Font, instance: usize, options: &InterpOptions) -> Result<Vec<AstrayPath>, InterpError> {
    let inst = font.instances.get(instance).ok_or(InterpError::UnknownInstance(instance))?;
    let (designspace, declared) = if options.keep_origin {
        (Designspace::for_discrete(font, &inst.location.in_order(&font.axes))?, None)
    } else {
        Designspace::for_static(font, &inst.location.in_order(&font.axes))?
    };
    let space = Space::new(font, instance, inst, designspace, options)?;
    let anchor = space.designspace.origin().map(|m| m.id.clone()).ok_or_else(|| InterpError::BadMasterSetup("the font has no masters".into()))?;
    let declared_space = match &declared {
        Some(_) => Some(Space::new(font, instance, inst, Designspace::for_discrete(font, &inst.location.in_order(&font.axes))?, options)?),
        None => None,
    };
    let manual = manual_weights(inst);
    let scope = MasterPairs { masters: font.masters.iter().map(|m| m.id.clone()).collect(), indicators: true };
    let look = |cache: &mut ModelCache, _: usize, g: &Arc<Glyph>| -> Result<Vec<AstrayPath>, InterpError> {
        if g.layers.len() < 2 {
            return Ok(Vec::new());
        }
        let space = declared_space.as_ref().filter(|_| g.layer(&anchor).is_none()).unwrap_or(&space);
        let Ok(sources) = GlyphSources::of(font, &space.designspace, &g.name) else { return Ok(Vec::new()) };
        let Ok((layers, _, weights)) = glyph_inputs(&space.designspace, g, &sources, &space.at(&g.name), manual.as_ref(), options, cache) else {
            return Ok(Vec::new());
        };
        let weight = |w: &[f64], i: usize| w.get(i).map_or(0.0, |w| w.abs());
        let of = |i: usize| weight(&weights.x, i).max(weight(&weights.y, i));
        let mut used: Vec<(f64, &Layer)> = layers.iter().enumerate().map(|(i, l)| (of(i), *l)).filter(|(w, _)| *w > WEIGHT_EPSILON).collect();
        used.sort_by(|a, b| b.0.total_cmp(&a.0));
        let used: Vec<&Layer> = used.into_iter().map(|(_, layer)| layer).collect();
        let here = astray::among(font, &g.name, &used);
        if here.is_empty() {
            return Ok(here);
        }
        // Told as for the whole glyph, so that every instance names the same drawing.
        let all = astray::of_glyph(font, &sources, &scope);
        let mut out: Vec<AstrayPath> = Vec::new();
        for h in here {
            let same = |x: &&AstrayPath| (x.shape, x.how) == (h.shape, h.how) && (x.layer_b == h.layer_a || x.layer_b == h.layer_b);
            let told = all.iter().find(same).cloned().unwrap_or(h);
            if !out.contains(&told) {
                out.push(told);
            }
        }
        Ok(out)
    };
    let all: &[Arc<Glyph>] = &font.glyphs;
    let found = parallel::map(all, ModelCache::new, look).map_err(|failure| parallel_error(all, failure))?;
    let mut found: Vec<AstrayPath> = found.into_iter().flatten().collect();
    if !found.is_empty()
        && glyphcraft_model::is_ufo_family(font.source.format)
        && let Some(rules) = crate::doc_rules::document_rules(font)
    {
        // The swaps of `build_instance`, on the glyphs the instance has.
        let origin = declared.as_deref().unwrap_or(&anchor);
        let mut glyphs: Vec<Arc<Glyph>> =
            all.iter().filter(|g| g.layer(origin).is_some() || !g.layers.iter().any(Layer::is_master_layer)).cloned().collect();
        let names: HashSet<String> = glyphs.iter().map(|g| g.name.clone()).collect();
        let swaps = crate::doc_rules::swaps_at(&rules, &inst.location.in_order(&font.axes), |n| names.contains(n));
        let renamed = crate::doc_rules::apply_swaps(&mut glyphs, &swaps).renamed;
        for path in &mut found {
            if let Some(holder) = renamed.get(&path.glyph) {
                path.drawn_as.clone_from(holder);
            }
        }
    }
    Ok(found)
}

/// The weights of the masters an instance states itself.
fn manual_weights(inst: &glyphcraft_model::Instance) -> Option<HashMap<&str, f64>> {
    (inst.manual_interpolation && !inst.interpolation.is_empty())
        .then(|| inst.interpolation.iter().filter(|(_, w)| w.is_finite()).map(|(id, w)| (id.as_str(), *w)).collect())
}

/// Those weights for every master, in the designspace's order: 0 for one the instance does not name.
fn stated_weights(designspace: &Designspace, manual: &HashMap<&str, f64>) -> Vec<(String, f64)> {
    designspace.masters().iter().map(|d| (d.id.clone(), manual.get(d.id.as_str()).copied().unwrap_or(0.0))).collect()
}

fn parallel_error(glyphs: &[Arc<Glyph>], failure: parallel::Failure<InterpError>) -> InterpError {
    match failure {
        parallel::Failure::Cancelled => InterpError::Cancelled,
        parallel::Failure::Failed(e) => e,
        parallel::Failure::Panicked { index, message } => {
            InterpError::Internal(format!("glyph `{}`: {message}", glyphs.get(index).map_or("", |g| g.name.as_str())))
        }
    }
}

/// `font` reduced to one master at the location of the instance at `instance` (an index into
/// `Font::instances`), everything master-bound interpolated.
pub fn instance_font(font: &Font, instance: usize, options: &InterpOptions) -> Result<Font, InterpError> {
    instance_font_with_notes(font, instance, options).map(|(f, _)| f)
}

/// [`instance_font`], with what the export report should say: that the instance was
/// extrapolated, and each glyph that could not be interpolated.
pub fn instance_font_with_notes(font: &Font, instance: usize, options: &InterpOptions) -> Result<(Font, Vec<String>), InterpError> {
    build_instance(font, instance, options, true, Part::Whole).map(|(font, notes, _)| (font, notes))
}

/// [`instance_font_with_notes`] where no glyph that cannot be interpolated fails the instance: an
/// exporting one takes the layer a glyph that does not export takes, and each is listed, in glyph
/// order, whatever its export flag. Such a drawing is wrong at the instance, so the caller refuses
/// the instance when the font it writes needs one. Only a glyph that does not export has a note.
/// A limit still fails the instance.
pub fn instance_font_with_stand_ins(font: &Font, instance: usize, options: &InterpOptions) -> Result<(Font, Vec<String>, Vec<StandIn>), InterpError> {
    build_instance(font, instance, options, false, Part::Whole)
}

/// The rules of the document `font` came from that swap glyphs in its static instances
/// ([`crate::doc_rules::document_rules`]); `None` for a font that is not of the UFO family.
pub fn instance_rules(font: &Font) -> Option<DocRules> {
    if glyphcraft_model::is_ufo_family(font.source.format) { crate::doc_rules::document_rules(font) } else { None }
}

/// The glyphs of [`instance_font_with_notes`] alone. The master, the kerning and the font's
/// information are not interpolated, for a caller that keeps them while only glyphs change. `rules`
/// is [`instance_rules`] of the font.
pub fn instance_glyphs(font: &Font, instance: usize, options: &InterpOptions, rules: Option<&DocRules>) -> Result<GlyphTable, InterpError> {
    build_instance(font, instance, options, true, Part::Glyphs(rules)).map(|(font, ..)| font.glyphs)
}

/// How much of an instance [`build_instance`] makes.
#[derive(Clone, Copy)]
enum Part<'r> {
    Whole,
    /// The glyphs, swapped by these rules of the document; the rest of the font stays as it is.
    Glyphs(Option<&'r DocRules>),
}

/// The instance font; with `strict`, an exporting glyph that cannot be interpolated fails it, and
/// without, every glyph that cannot be interpolated is listed.
fn build_instance(
    font: &Font,
    instance: usize,
    options: &InterpOptions,
    strict: bool,
    part: Part<'_>,
) -> Result<(Font, Vec<String>, Vec<StandIn>), InterpError> {
    let inst = font.instances.get(instance).ok_or(InterpError::UnknownInstance(instance))?;
    let label = if inst.name.is_empty() { format!("#{instance}") } else { inst.name.clone() };
    let (designspace, declared) = if options.keep_origin {
        (Designspace::for_discrete(font, &inst.location.in_order(&font.axes))?, None)
    } else {
        Designspace::for_static(font, &inst.location.in_order(&font.axes))?
    };
    let space = Space::new(font, instance, inst, designspace, options)?;
    let Space { designspace, location, at, .. } = &space;
    // `anchor` is the origin of the model; `origin` the declared one, which the layers and kerning
    // name and what does not interpolate in them comes from (for the master's own values see
    // `values_master`). They differ only where the declared one cannot span the axes.
    let anchor = designspace.origin().ok_or_else(|| InterpError::BadMasterSetup("the font has no masters".into()))?;
    let origin_id = declared.as_deref().unwrap_or(&anchor.id);
    let origin = font.master(origin_id).map_err(|_| InterpError::UnknownMaster(origin_id.to_string()))?;
    if font.glyphs.len() > MAX_GLYPHS {
        return Err(InterpError::LimitExceeded { what: "glyphs", limit: MAX_GLYPHS });
    }
    // The declared origin's own, for the glyphs the anchor does not have.
    let declared_space = match &declared {
        Some(_) => Some(Space::new(font, instance, inst, Designspace::for_discrete(font, &inst.location.in_order(&font.axes))?, options)?),
        None => None,
    };
    let mut notes = Vec::new();
    if beyond_masters(designspace, location) {
        if !options.extrapolate {
            return Err(InterpError::OutsideDesignspace { what: format!("instance `{label}`") });
        }
        notes.push(format!("instance `{label}` lies outside the masters and was extrapolated"));
    }
    if declared.is_some() {
        notes.push(format!(
            "no master differs from the origin `{}` on some axis alone, so instance `{label}` is interpolated from `{}`",
            font.master_label(origin),
            anchor.label
        ));
    }
    let manual = manual_weights(inst);

    // Master-bound values.
    let bound = match part {
        Part::Glyphs(_) => None,
        Part::Whole => {
            let weights = match &manual {
                Some(m) => {
                    let w = stated_weights(designspace, m);
                    MasterWeights { y: w.clone(), x: w }
                }
                None => {
                    let mut cache = ModelCache::new();
                    let x = bound_weights(font, designspace, &at.x, options, &mut cache)?;
                    let y = match &at.y {
                        Some(y) => bound_weights(font, designspace, y, options, &mut cache)?,
                        None => x.clone(),
                    };
                    MasterWeights { x, y }
                }
            };
            let master = interpolate_master(font, origin, &weights, &inst.location.in_order(&font.axes), Some(inst), &mut notes)?;
            Some((weights, master))
        }
    };

    // Glyphs.
    let build = |cache: &mut ModelCache, _: usize, g: &Arc<Glyph>| -> Result<Built, InterpError> {
        let mut notes = Vec::new();
        let mut out = Glyph::clone(g);
        let must_interpolate = strict && g.export;
        let mut failed = None;
        let space = declared_space.as_ref().filter(|_| g.layer(&anchor.id).is_none()).unwrap_or(&space);
        let designspace = &space.designspace;
        let sources = match GlyphSources::of(font, designspace, &g.name) {
            Ok(sources) => sources,
            Err(e) if !must_interpolate && !matches!(e, InterpError::LimitExceeded { .. }) => {
                let layer = g.layer(&origin.id).cloned();
                if !g.export {
                    notes.push(match &layer {
                        Some(_) => format!(
                            "glyph `{}` does not export and cannot be interpolated ({e}); the instance takes its layer in the origin master",
                            g.name
                        ),
                        None => format!("glyph `{}` has no layer in the origin master, so the instance leaves it out", g.name),
                    });
                }
                // A listed glyph stays in the font, where the export lists can still name it.
                let layer = layer.or_else(|| (!strict).then(|| Layer::new(&origin.id, 0.0)));
                let glyph = layer.map(|layer| {
                    out.layers = vec![as_master_layer(layer, &origin.id)];
                    Arc::new(out)
                });
                return Ok(Built { glyph, notes, issues: stroke::Issues::default(), failed: (!strict).then_some(e) });
            }
            Err(e) => return Err(e),
        };
        if sources.main.is_empty() {
            out.layers = g.layers.iter().filter(|l| l.master == origin.id && l.is_master_layer()).cloned().collect();
            return Ok(Built { glyph: Some(Arc::new(out)), notes, issues: stroke::Issues::default(), failed: None });
        }
        // As fontmake's instancer: the declared origin's glyphs make the instance.
        if g.layer(&origin.id).is_none() {
            notes.push(format!("glyph `{}` has no layer in the origin master, so the instance leaves it out", g.name));
            return Ok(Built { glyph: None, notes, issues: stroke::Issues::default(), failed: None });
        }
        let at = space.at(&g.name);
        let mut issues = stroke::Issues::default();
        let layer = match glyph_inputs(designspace, g, &sources, &at, manual.as_ref(), options, cache).and_then(|(layers, locations, w)| {
            let heaviest = w.x.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).map_or(0, |(i, _)| i);
            let linked = linked(font, g, &layers);
            // As fontmake's instancer: the vertical origin is the origin master's, not interpolated.
            let vert_origin = linked.iter().find(|l| l.master == origin.id && l.is_master_layer()).map(|l| l.info.vert_origin);
            let fallback = linked.get(heaviest).map(|l| Layer::clone(l));
            let filled = with_smart_defaults(font, with_vertical_defaults(font, linked));
            let filled: Vec<&Layer> = filled.iter().map(|l| l.as_ref()).collect();
            let mut combined = combine(&filled, &w, false, &mut issues)?;
            if let Some(layer) = combined.as_mut()
                && let Some(vert_origin) = vert_origin
            {
                layer.info.vert_origin = vert_origin;
            }
            if let Some(layer) = combined.as_mut()
                && options.hoi
            {
                apply_hoi(designspace, &layers, &locations, &w, layer)?;
            }
            Ok((combined, fallback))
        }) {
            Ok((Some(layer), _)) => layer,
            Ok((None, fallback)) => {
                if must_interpolate {
                    return Err(incompatible(font, &sources));
                }
                if !strict {
                    failed = Some(incompatible(font, &sources));
                }
                if !g.export {
                    notes.push(format!("glyph `{}` does not export and its layers do not match; the instance takes its nearest layer", g.name));
                }
                fallback.ok_or_else(|| incompatible(font, &sources))?
            }
            Err(e) if !must_interpolate && !matches!(e, InterpError::LimitExceeded { .. }) => {
                let first = sources.main.first().and_then(|s| g.layers.iter().find(|l| l.id == s.layer_id)).cloned();
                if !g.export {
                    notes.push(format!("glyph `{}` does not export and cannot be interpolated ({e}); the instance takes its first layer", g.name));
                }
                match first {
                    Some(layer) => {
                        failed = (!strict).then_some(e);
                        layer
                    }
                    None if g.export => return Err(e),
                    None => return Ok(Built { glyph: None, notes, issues, failed: (!strict).then_some(e) }),
                }
            }
            Err(e) => return Err(e),
        };
        out.layers = vec![as_master_layer(layer, &origin.id)];
        Ok(Built { glyph: Some(Arc::new(out)), notes, issues, failed })
    };
    // Each glyph on its own, then what they made and noted in glyph order.
    let all: &[Arc<Glyph>] = &font.glyphs;
    let built = parallel::map(all, ModelCache::new, build).map_err(|failure| parallel_error(all, failure))?;
    let mut glyphs = Vec::with_capacity(built.len());
    let mut stand_ins = Vec::new();
    // Glyphs the report names, one list per kind of [`stroke::Issues`].
    let (mut differ, mut expressions, mut vanished, mut doubled) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for (g, mut made) in all.iter().zip(built) {
        notes.append(&mut made.notes);
        for (found, names) in [
            (made.issues.differ, &mut differ),
            (made.issues.expression, &mut expressions),
            (made.issues.vanished, &mut vanished),
            (made.issues.doubled_anchors, &mut doubled),
        ] {
            if found {
                names.push(g.name.as_str());
            }
        }
        glyphs.extend(made.glyph);
        stand_ins.extend(made.failed.map(|error| StandIn { glyph: g.name.clone(), source: g.name.clone(), error }));
    }
    for (names, what) in [
        (
            differ,
            "the masters disagree on having a stroke, on its join, cap, fill or mask, or on the number of width points on a segment (a master without a stroke counts as width 0; the rest is the heaviest master's)",
        ),
        (expressions, "a stroke value is an expression, so the heaviest master's is kept"),
        (vanished, "a stroke's width comes out as 0, so its path has no stroke"),
        (doubled, "a master has two anchors of one name, and the last of each counts"),
    ] {
        if !names.is_empty() {
            let more = names.len().saturating_sub(MAX_NAMED_GLYPHS);
            let list = names.iter().take(MAX_NAMED_GLYPHS).map(|n| format!("`{n}`")).collect::<Vec<_>>().join(", ");
            let rest = if more > 0 { format!(" and {more} more") } else { String::new() };
            notes.push(format!("instance `{label}`: {what}: {list}{rest}"));
        }
    }

    // A designspace's own rules swap glyphs in a static instance, as fontmake's instancer does.
    let mut renamed = HashMap::new();
    let read = match part {
        Part::Whole => instance_rules(font),
        Part::Glyphs(_) => None,
    };
    let rules = match part {
        Part::Whole => read.as_ref(),
        Part::Glyphs(rules) => rules,
    };
    if let Some(rules) = rules {
        if rules.truncated {
            notes.push(crate::doc_rules::cut_note());
        }
        let names: HashSet<String> = glyphs.iter().map(|g| g.name.clone()).collect();
        let swaps = crate::doc_rules::swaps_at(rules, &inst.location.in_order(&font.axes), |n| names.contains(n));
        let swapped = crate::doc_rules::apply_swaps(&mut glyphs, &swaps);
        for (old, new) in swapped.failed {
            notes
                .push(format!("the designspace rule that substitutes `{new}` for `{old}` names a glyph the instance does not have and was left out"));
        }
        renamed = swapped.renamed;
        for s in &mut stand_ins {
            if let Some(holder) = renamed.get(&s.glyph) {
                s.glyph.clone_from(holder);
            }
        }
    }

    // As fontmake's instancer: a source that states classes gives them to the instance on it.
    let categories = source_categories(font, &inst.location.in_order(&font.axes));
    if let Some(categories) = categories {
        let read_from = ufo_classes::read_source(font);
        take_categories(categories, read_from.as_deref().unwrap_or(origin), &mut glyphs);
    }

    let mut out = font.clone();
    let Some((weights, mut master)) = bound else {
        out.glyphs = GlyphTable::from_glyphs(glyphs);
        return Ok((out, notes, stand_ins));
    };
    if glyphcraft_model::is_ufo_family(font.source.format) {
        ufo_instance_info(font, &inst.location.in_order(&font.axes), &weights.x, &mut out, &mut master);
    }
    let mut kerning = interpolate_kerning(font, &weights.x, &origin.id, options.round_kerning)?;
    if let Some(categories) = categories {
        keep_categories(categories, &mut master);
    }
    // The pairs are interpolated under the names the masters kern; the swaps then rename them.
    crate::doc_rules::rename_references(&renamed, &mut kerning, &mut out.groups, &mut master);
    out.kerning = Arc::new(kerning);
    // The master keeps the feature file of the origin, as fontmake's instancer takes the default
    // source's. It has one of its own where the instance's part of the discrete axes has another
    // default source than the font.
    out.masters = Arc::new(vec![master]);
    out.glyphs = GlyphTable::from_glyphs(glyphs);
    // The kerning is made to fit the glyphs' groups.
    ufo_kept::forget_sources(&mut out);
    Ok((out, notes, stand_ins))
}

/// The `public.openTypeCategories` of the source a static instance at the design `location` takes
/// in place of the default source's (ufo2ft's instantiator, 3.11; MIT License): the map of the
/// master at that location, else of the default source of the location's part of the discrete
/// axes, when it says something else than that of the font's origin or of the source the glyphs were
/// read from. `None` otherwise, and for a font that is not of the UFO family.
pub fn source_categories<'f>(font: &'f Font, location: &[f64]) -> Option<&'f Dict> {
    if !glyphcraft_model::is_ufo_family(font.source.format) {
        return None;
    }
    let at = match font.master_at(location) {
        Some(master) => master,
        None if regions::has_discrete_axes(font) => font.master(&Designspace::for_discrete(font, location).ok()?.origin()?.id).ok()?,
        None => return None,
    };
    let map = ufo_classes::kept_map(&at.extra).filter(|m| !m.is_empty())?;
    let designspace = Designspace::new(font).ok()?;
    let origin = font.master(&designspace.origin()?.id).ok()?;
    // The instance's master is made of the origin, and its glyphs hold the classes of the source they
    // were read from.
    let unlike = |m: &Master| ufo_classes::kept_map(&m.extra) != Some(map);
    (unlike(origin) || ufo_kept::default_source(font).is_some_and(|m| unlike(&m))).then_some(map)
}

/// Gives the instance's glyphs the class map of a source. `origin` is the master whose classes the
/// glyphs hold.
/// A glyph whose stored class is not what the origin's map says was classed since the file was
/// read, and keeps it.
fn take_categories(categories: &Dict, origin: &Master, glyphs: &mut [Arc<Glyph>]) {
    let read = ufo_classes::kept_map(&origin.extra);
    for g in glyphs.iter_mut() {
        let own = g.info.opentype_category.as_deref();
        if own.is_some_and(|c| read.and_then(|m| m.get(&g.name)).and_then(Value::as_str) != Some(c)) {
            continue;
        }
        let new = categories.get(&g.name).and_then(Value::as_str);
        if new != own {
            let new = new.map(str::to_string);
            Arc::make_mut(g).info.opentype_category = new;
        }
    }
}

/// Gives the instance's one master the class map of a source.
fn keep_categories(categories: &Dict, master: &mut Master) {
    let mut lib = master.extra.get(Family::Ufo, UFO_LIB).and_then(Value::as_dict).cloned().unwrap_or_default();
    lib.insert(ufo_classes::OPENTYPE_CATEGORIES, Value::Dict(categories.clone()));
    master.extra.insert(Family::Ufo, UFO_LIB, Value::Dict(lib));
}

/// The master-bound values of `font` at the design coordinates `location` (one per font axis): the
/// [`values_master`] with its metrics, stems, alignment zones, Family Alignment Zones and numeric
/// parameters interpolated as an instance there would have them ([`instance_font_with_notes`]).
/// It has the origin master's id. The second value lists what was kept from one master because the
/// masters differ (zone counts).
pub fn master_at(font: &Font, location: &[f64], options: &InterpOptions) -> Result<(Master, Vec<String>), InterpError> {
    let (designspace, declared) = Designspace::for_static(font, location)?;
    let anchor = designspace.origin().ok_or_else(|| InterpError::BadMasterSetup("the font has no masters".into()))?;
    let origin_id = declared.as_deref().unwrap_or(&anchor.id);
    let origin = font.master(origin_id).map_err(|_| InterpError::UnknownMaster(origin_id.to_string()))?;
    let x_at = designspace.location_from_design(location)?;
    let at = At { y: y_location(&designspace, &x_at, options), x: x_at };
    let mut cache = ModelCache::new();
    let x = bound_weights(font, &designspace, &at.x, options, &mut cache)?;
    let y = match &at.y {
        Some(y) => bound_weights(font, &designspace, y, options, &mut cache)?,
        None => x.clone(),
    };
    let mut notes = Vec::new();
    let master = interpolate_master(font, origin, &MasterWeights { x, y }, location, None, &mut notes)?;
    Ok((master, notes))
}

/// Whether `location` lies beyond the masters on some axis: outside the axis ranges, or inside a
/// range an axis mapping widened past the masters. Either way the model extrapolates there.
fn beyond_masters(designspace: &Designspace, location: &Location) -> bool {
    designspace.classify(location) == Placement::Outside || !axes_beyond_masters(designspace, location).is_empty()
}

/// The smallest and the largest of `values`; the minimum is above the maximum when there are none.
fn span(values: impl Iterator<Item = f64>) -> (f64, f64) {
    values.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), x| (lo.min(x), hi.max(x)))
}

/// The axes (indexes into the designspace's axes) on which `location` lies beyond the masters:
/// outside the axis range, or inside a range an axis mapping widened past the masters.
pub fn axes_beyond_masters(designspace: &Designspace, location: &Location) -> Vec<usize> {
    // One axis's range is tested by moving the origin along that axis alone, which needs an
    // origin inside every range.
    let origin = designspace.origin().map(|m| &m.location).filter(|o| designspace.classify(o) == Placement::Inside);
    location
        .0
        .iter()
        .enumerate()
        .filter(|&(i, &v)| {
            let off_range = origin.is_some_and(|o| {
                let mut probe = o.clone();
                let Some(slot) = probe.0.get_mut(i) else { return false };
                *slot = v;
                designspace.classify(&probe) == Placement::Outside
            });
            let (lo, hi) = span(designspace.masters().iter().filter_map(|m| m.location.0.get(i).copied()));
            off_range || (lo <= hi && (v < lo || v > hi))
        })
        .map(|(i, _)| i)
        .collect()
}

/// For each of `instances` (indexes into `Font::instances`), the axes (indexes into `Font::axes`)
/// on which it lies beyond the masters, so that a static export extrapolates it; the test
/// [`instance_font_with_notes`] makes. A variable font setting and an unknown index have none.
/// When the font's designspace cannot be built (two axes with one tag, an unusable mapping) or
/// the instance's location cannot be read, each coordinate is compared with the masters' range
/// on its axis.
pub fn instances_beyond_masters(font: &Font, instances: &[usize]) -> Vec<Vec<usize>> {
    let designspace = Designspace::new(font).ok();
    instances
        .iter()
        .map(|&i| {
            let Some(inst) = font.instances.get(i).filter(|inst| inst.kind.as_deref() != Some("variable")) else { return Vec::new() };
            let own = regions::has_discrete_axes(font).then(|| Designspace::for_discrete(font, &inst.location.in_order(&font.axes)).ok()).flatten();
            let modelled = own.as_ref().or(designspace.as_ref()).and_then(|ds| {
                let location = ds.instance_location(font, i).ok()?;
                Some(axes_beyond_masters(ds, &location).into_iter().filter_map(|k| ds.axes().get(k).map(|a| a.font_axis)).collect())
            });
            modelled.unwrap_or_else(|| {
                (0..font.axes.len())
                    .filter(|&k| {
                        let (lo, hi) = span(font.masters.iter().map(|m| m.location.design(&font.axes, k)));
                        let v = inst.location.design(&font.axes, k);
                        lo <= hi && (v < lo || v > hi)
                    })
                    .collect()
            })
        })
        .collect()
}

/// The instances among `instances` that a static export leaves out under the font's Ignore out
/// of bounds instances parameter: those beyond the masters ([`instances_beyond_masters`]), each
/// with the reason, naming the axes. Empty while the parameter is off and for a font with fewer
/// than two masters, whose single location spans nothing.
pub fn out_of_bounds(font: &Font, instances: &[usize]) -> Vec<(usize, String)> {
    if font.masters.len() < 2 || !crate::params::ignores_out_of_bounds(font) {
        return Vec::new();
    }
    instances
        .iter()
        .zip(instances_beyond_masters(font, instances))
        .filter(|(_, beyond)| !beyond.is_empty())
        .map(|(&i, beyond)| {
            let tags: Vec<&str> = beyond.iter().filter_map(|&k| font.axes.get(k)).map(|a| a.tag.as_str()).collect();
            (i, format!("it lies beyond the masters on {}, and Ignore out of bounds instances is on", tags.join(", ")))
        })
        .collect()
}

/// `indices` without the instances [`out_of_bounds`] names, and one warning for each left out.
pub fn without_out_of_bounds(font: &Font, indices: Vec<usize>) -> (Vec<usize>, Vec<String>) {
    let dropped = out_of_bounds(font, &indices);
    if dropped.is_empty() {
        return (indices, Vec::new());
    }
    let kept = indices.into_iter().filter(|i| !dropped.iter().any(|(d, _)| d == i)).collect();
    let warnings = dropped
        .iter()
        .map(|(i, why)| {
            let name = font.instances.get(*i).map_or("", |inst| inst.name.as_str());
            format!("instance `{name}` is not exported: {why}")
        })
        .collect();
    (kept, warnings)
}

/// An internal location for horizontal values and, with InterpolationWeightY, another for
/// vertical ones.
#[derive(Clone, Debug)]
struct At {
    x: Location,
    y: Option<Location>,
}

/// The weight of each master for horizontal and for vertical values.
struct MasterWeights {
    x: Vec<(String, f64)>,
    y: Vec<(String, f64)>,
}

/// The weight of each source for horizontal and for vertical values.
#[derive(Clone, Debug, PartialEq)]
struct Weights {
    x: Vec<f64>,
    y: Vec<f64>,
}

/// The weight axis is the axis tagged `wght`.
fn weight_axis(designspace: &Designspace) -> Option<usize> {
    designspace.axis("wght").map(|(i, _)| i)
}

/// `location` with InterpolationWeightY's value on the weight axis; `None` without the
/// parameter, without a weight axis, or when the value is the instance's own.
fn y_location(designspace: &Designspace, location: &Location, options: &InterpOptions) -> Option<Location> {
    let value = options.weight_y?;
    let axis = weight_axis(designspace)?;
    let mut y = location.clone();
    let slot = y.0.get_mut(axis)?;
    if (*slot - value).abs() <= f64::EPSILON {
        return None;
    }
    *slot = value;
    Some(y)
}

/// The vertical location of a glyph Local Interpolation moves: InterpolationWeightY shifts its
/// weight by as much as it shifts the instance's.
fn local_at_y(designspace: &Designspace, local: &Location, instance: &Location, at: &At) -> Option<Location> {
    let y = at.y.as_ref()?;
    let axis = weight_axis(designspace)?;
    let shift = y.0.get(axis)? - instance.0.get(axis)?;
    let mut out = local.clone();
    *out.0.get_mut(axis)? += shift;
    Some(out)
}

/// The Local Interpolation parameter of `inst`: the glyphs it names and their location. The
/// value is one coordinate per axis, then `include:` and a comma-separated list of glyph names;
/// axes without a coordinate keep the instance's.
fn local_interpolation<'f>(
    font: &'f Font,
    designspace: &Designspace,
    inst: &'f glyphcraft_model::Instance,
    location: &Location,
) -> Result<Option<(HashSet<&'f str>, Location)>, InterpError> {
    let Some(p) = inst.params.0.iter().chain(font.info.params.0.iter()).find(|p| !p.disabled && p.name == LOCAL_INTERPOLATION) else {
        return Ok(None);
    };
    let bad = |reason: &str| InterpError::BadParameter { name: LOCAL_INTERPOLATION.into(), reason: reason.into() };
    let text = p.value.as_str().ok_or_else(|| bad("it is not text"))?;
    let mut at = location.clone();
    let mut names = HashSet::new();
    let mut axis = 0;
    for part in text.split(';').map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(list) = part.strip_prefix("include:") {
            names.extend(list.split(',').map(str::trim).filter(|s| !s.is_empty()));
            continue;
        }
        let v: f64 = part.parse().map_err(|_| bad("an axis value is not a number"))?;
        if !v.is_finite() || v.abs() > MAX_COORDINATE {
            return Err(bad("an axis value is not a usable number"));
        }
        let Some(font_axis) = designspace.axes().iter().position(|a| a.font_axis == axis) else {
            return Err(bad("it has more values than the font has axes"));
        };
        if let Some(slot) = at.0.get_mut(font_axis) {
            *slot = v;
        }
        axis += 1;
    }
    Ok((!names.is_empty()).then_some((names, at)))
}

/// The layers a glyph interpolates from at `at`, their locations and their weights.
fn glyph_inputs<'g>(
    designspace: &Designspace,
    glyph: &'g Glyph,
    sources: &GlyphSources,
    at: &At,
    manual: Option<&HashMap<&str, f64>>,
    options: &InterpOptions,
    cache: &mut ModelCache,
) -> Result<(Vec<&'g Layer>, Vec<Location>, Weights), InterpError> {
    let mut chosen: Vec<&Source> = sources.at(&at.x);
    // As fontmake's instancer: when the glyph is drawn at the origin, sources left empty elsewhere
    // are skipped.
    let is_empty = |s: &Source| glyph.layers.iter().find(|l| l.id == s.layer_id).is_none_or(|l| l.shapes.is_empty());
    let origin = designspace.origin().map(|m| m.id.as_str());
    if chosen.iter().any(|s| s.is_master && Some(s.master.as_str()) == origin && !is_empty(s)) {
        chosen.retain(|s| !is_empty(s));
    }
    let layers = chosen
        .iter()
        .map(|s| {
            glyph
                .layers
                .iter()
                .find(|l| l.id == s.layer_id)
                .ok_or_else(|| InterpError::UnknownLayer { glyph: glyph.name.clone(), layer: s.layer_id.clone() })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let weights = match manual {
        Some(m) => {
            let of = |id: &str| m.get(id).copied().unwrap_or(0.0);
            let mut w: Vec<f64> = chosen.iter().map(|s| if s.is_master { of(&s.master) } else { 0.0 }).collect();
            let total: f64 = designspace.masters().iter().map(|d| of(&d.id)).sum();
            share_out(&mut w, total, chosen.iter().position(|s| s.is_master && Some(s.master.as_str()) == origin).unwrap_or(0));
            Weights { y: w.clone(), x: w }
        }
        None => {
            if beyond_masters(designspace, &at.x) && !options.extrapolate {
                return Err(InterpError::OutsideDesignspace { what: format!("glyph `{}` at the instance", glyph.name) });
            }
            let space = designspace.model_space(chosen.iter().map(|s| &s.location));
            let locations = chosen.iter().map(|s| space.at(&s.location)).collect::<Result<Vec<_>, _>>()?;
            let model = cache.get(&locations, options.extrapolate)?;
            let x = clean(model.master_scalars(&space.at(&at.x)?.0));
            let y = match &at.y {
                Some(y) => clean(model.master_scalars(&space.at(y)?.0)),
                None => x.clone(),
            };
            Weights { x, y }
        }
    };
    Ok((layers, chosen.iter().map(|s| s.location.clone()).collect(), weights))
}

/// Scales `weights` to add up to `total`, what all masters' manual weights add up to, when the
/// masters a glyph lacks hold some of it. When they hold all of it, the source at `origin` gets
/// it.
fn share_out(weights: &mut [f64], total: f64, origin: usize) {
    let present: f64 = weights.iter().sum();
    if (total - present).abs() <= WEIGHT_EPSILON {
        return;
    }
    if present.abs() > WEIGHT_EPSILON {
        weights.iter_mut().for_each(|w| *w *= total / present);
    } else if let Some(w) = weights.get_mut(origin) {
        *w += total - present;
    }
}

/// `out`, the linear interpolation of `layers` (at `locations`, internal coordinates) with
/// `weights`, with its nodes bent along the layers' higher-order interpolation curves
/// ([`crate::hoi::apply`]), the layers as [`combine`] reads them. Layers without curves leave it
/// untouched.
fn apply_hoi(designspace: &Designspace, layers: &[&Layer], locations: &[Location], weights: &Weights, out: &mut Layer) -> Result<(), InterpError> {
    if !layers.iter().any(|l| hoi::has_curves(l)) {
        return Ok(());
    }
    let resolved: Vec<Cow<Layer>> = layers.iter().map(|l| l.resolved()).collect();
    let layers: Vec<&Layer> = resolved.iter().map(|l| &**l).collect();
    let normalized = locations.iter().map(|l| designspace.to_normalized(l).map(|n| n.0)).collect::<Result<Vec<_>, _>>()?;
    let tags: Vec<&str> = designspace.axes().iter().map(|a| a.tag.as_str()).collect();
    hoi::apply(out, &layers, &normalized, &weights.x, &weights.y, &tags)
}

fn incompatible(font: &Font, sources: &GlyphSources) -> InterpError {
    let scope = MasterPairs { masters: font.masters.iter().map(|m| m.id.clone()).collect(), indicators: true };
    InterpError::Incompatible { glyph: sources.glyph.clone(), mismatches: compat::check_glyph(font, sources, &scope).first_mismatch }
}

/// `layer` as the instance font's master layer of `master`.
fn as_master_layer(mut layer: Layer, master: &str) -> Layer {
    layer.id = master.to_string();
    layer.master = master.to_string();
    layer.info.name = None;
    layer.info.attrs.coordinates.clear();
    layer.info.attrs.axis_rules.clear();
    layer
}

/// Which numbers of a layer interpolate, read from every layer at once.
struct Plan {
    vert_width: bool,
    vert_origin: bool,
    /// Per shape: for a component, whether every layer stores it decomposed with the same scale,
    /// rotation and slant (only the position then interpolates) and the smart properties every
    /// layer sets.
    components: Vec<Option<(bool, Vec<String>)>>,
    /// Anchor names every layer has, in the first layer's order.
    anchors: Vec<String>,
}

/// Whether the paths `p` and `q` have the same segments, node for node from their start nodes on.
/// An on-curve node without handles before it ends a line whatever its kind.
fn same_segments(p: &Path, q: &Path) -> bool {
    if p.closed != q.closed || p.nodes.len() != q.nodes.len() {
        return false;
    }
    // The node before the start node is the last one, going round.
    let mut after_handle = p.closed && p.from_start().last().is_some_and(|n| !n.on_curve());
    p.from_start().zip(q.from_start()).all(|(a, b)| {
        let same = a.kind == b.kind || (a.on_curve() && b.on_curve() && !after_handle);
        after_handle = !a.on_curve();
        same
    })
}

/// The plan for `layers`, or `None` when their shapes do not correspond.
fn plan(layers: &[&Layer]) -> Option<Plan> {
    let first = layers.first()?;
    let mut components = Vec::with_capacity(first.shapes.len());
    for l in layers {
        if l.shapes.len() != first.shapes.len() {
            return None;
        }
    }
    for (i, shape) in first.shapes.iter().enumerate() {
        let others = layers.iter().map(|l| l.shapes.get(i));
        match shape {
            Shape::Path(p) => {
                for o in others {
                    match o {
                        Some(Shape::Path(q)) if same_segments(p, q) => {}
                        _ => return None,
                    }
                }
                components.push(None);
            }
            Shape::Component(c) => {
                let mut same_frame = true;
                let mut smart: Vec<String> = c.info.smart_values.iter().map(|v| v.property.clone()).collect();
                for o in others {
                    let Some(Shape::Component(d)) = o else { return None };
                    if d.glyph != c.glyph {
                        return None;
                    }
                    same_frame &= match (c.transform, d.transform) {
                        (Transform::Decomposed { scale, angle, slant, .. }, Transform::Decomposed { scale: s2, angle: a2, slant: sl2, .. }) => {
                            scale == s2 && angle == a2 && slant == sl2
                        }
                        _ => false,
                    };
                    smart.retain(|name| d.info.smart_values.iter().any(|v| &v.property == name));
                }
                components.push(Some((same_frame, smart)));
            }
            other => {
                for o in others {
                    if o.map(std::mem::discriminant) != Some(std::mem::discriminant(other)) {
                        return None;
                    }
                }
                components.push(None);
            }
        }
    }
    let mut anchors: Vec<String> = Vec::new();
    for a in &first.anchors {
        if !anchors.contains(&a.name) && layers.iter().all(|l| l.anchors.iter().any(|b| b.name == a.name)) {
            anchors.push(a.name.clone());
        }
    }
    Some(Plan {
        vert_width: layers.iter().all(|l| l.info.vert_width.is_some()),
        vert_origin: layers.iter().all(|l| l.info.vert_origin.is_some()),
        components,
        anchors,
    })
}

/// `layers` of `glyph` with the widths of the masters they follow ([`with_linked_metrics`]).
fn linked<'l>(font: &Font, glyph: &'l Glyph, layers: &[&'l Layer]) -> Vec<std::borrow::Cow<'l, Layer>> {
    layers.iter().copied().map(|l| with_linked_metrics(font, glyph, l)).collect()
}

/// `layers` with the vertical advance a layer leaves unstated made explicit when another layer
/// states one: the typographic ascender minus descender of the layer's master. The UFO reader
/// drops a stated value that equals the default, so a master at the default would otherwise stop
/// the others' from interpolating.
fn with_vertical_defaults<'l>(font: &Font, layers: Vec<std::borrow::Cow<'l, Layer>>) -> Vec<std::borrow::Cow<'l, Layer>> {
    let any_width = layers.iter().any(|l| l.info.vert_width.is_some());
    layers
        .into_iter()
        .map(|mut l| {
            if any_width && l.info.vert_width.is_none() {
                l.to_mut().info.vert_width = Some(default_vertical_advance(font, &l.master));
            }
            l
        })
        .collect()
}

/// `layers` with the value of a smart property that a component leaves unset made explicit when
/// the same component sets it on another layer: the end of the property's range that the smart
/// glyph's default pole layer draws, which is what the component shows without a value.
fn with_smart_defaults<'l>(font: &Font, mut layers: Vec<std::borrow::Cow<'l, Layer>>) -> Vec<std::borrow::Cow<'l, Layer>> {
    let sets_values = |s: &Shape| matches!(s, Shape::Component(c) if !c.info.smart_values.is_empty());
    if !layers.iter().any(|l| l.shapes.iter().any(sets_values)) {
        return layers;
    }
    let count = layers.iter().map(|l| l.shapes.len()).max().unwrap_or(0);
    for i in 0..count {
        let component = |l: &Layer| match l.shapes.get(i) {
            Some(Shape::Component(c)) => Some(c.clone()),
            _ => None,
        };
        // Shapes that do not correspond are refused later.
        let Some(set): Option<Vec<_>> = layers.iter().map(|l| component(l.as_ref())).collect() else { continue };
        let Some(first) = set.first() else { continue };
        if set.iter().all(|c| c.info.smart_values.is_empty()) || set.iter().any(|c| c.glyph != first.glyph) {
            continue;
        }
        let Some(base) = font.glyph(&first.glyph) else { continue };
        for part in &base.info.parts {
            let has = |c: &glyphcraft_model::Component| c.info.smart_values.iter().any(|v| v.property == part.name);
            if !set.iter().any(has) {
                continue;
            }
            for (layer, _) in layers.iter_mut().zip(&set).filter(|(_, c)| !has(c)) {
                let mut poles: Vec<&Layer> = glyphcraft_model::smart::pole_layers(base, &layer.master).collect();
                poles.sort_by_key(|l| !l.is_master_layer());
                let Some(end) = poles.first().and_then(|l| l.info.attrs.smart_poles.iter().find(|p| p.property == part.name)) else { continue };
                let value = if end.top { part.top_value } else { part.bottom_value };
                if let Some(Shape::Component(c)) = layer.to_mut().shapes.get_mut(i) {
                    c.info.smart_values.push(glyphcraft_model::SmartValue { property: part.name.clone(), value });
                }
            }
        }
    }
    layers
}

/// The typographic ascender minus descender of master `id`: the parameter, else the metric.
fn default_vertical_advance(font: &Font, id: &str) -> f64 {
    let master = font.masters.iter().find(|m| m.id == id);
    let number = |name: &str, kind: &str| {
        master
            .and_then(|m| m.params.get_spelled(name))
            .or_else(|| font.info.params.get_spelled(name))
            .and_then(Value::as_num)
            .map(|n| n.as_f64())
            .or_else(|| master.map(|m| font.metric_pos(m, kind, 0.0)))
            .unwrap_or(0.0)
    };
    number("typoAscender", "ascender") - number("typoDescender", "descender")
}

/// The numbers of `layer` in the plan's order, each with whether it is vertical. A path's nodes go
/// from its start node on, wherever its list begins.
fn numbers(layer: &Layer, plan: &Plan, out: &mut Vec<(f64, bool)>) -> Result<(), InterpError> {
    out.push((layer.width, false));
    if plan.vert_width {
        out.push((layer.info.vert_width.unwrap_or(0.0), true));
    }
    if plan.vert_origin {
        out.push((layer.info.vert_origin.unwrap_or(0.0), true));
    }
    for (shape, how) in layer.shapes.iter().zip(&plan.components) {
        match (shape, how) {
            (Shape::Path(p), _) => out.extend(p.from_start().flat_map(|n| [(n.x, false), (n.y, true)])),
            (Shape::Component(c), Some((same_frame, smart))) => {
                if *same_frame {
                    if let Transform::Decomposed { pos, .. } = c.transform {
                        out.extend([(pos.0, false), (pos.1, true)]);
                    }
                } else {
                    let [xx, yx, xy, yy, dx, dy] = c.affine().as_coeffs();
                    out.extend([(xx, false), (yx, true), (xy, false), (yy, true), (dx, false), (dy, true)]);
                }
                for name in smart {
                    out.push((c.info.smart_values.iter().find(|v| &v.property == name).map_or(0.0, |v| v.value), false));
                }
            }
            _ => {}
        }
        if out.len() > MAX_LAYER_NUMBERS {
            return Err(InterpError::LimitExceeded { what: "numbers in one layer", limit: MAX_LAYER_NUMBERS });
        }
    }
    for name in &plan.anchors {
        if let Some(a) = layer.anchors.iter().rfind(|a| &a.name == name) {
            out.extend([(a.x, false), (a.y, true)]);
        }
    }
    Ok(())
}

/// Whether each anchor is the last of its name.
fn last_of_name(anchors: &[Anchor]) -> Vec<bool> {
    let mut seen = HashSet::new();
    let mut lasts: Vec<bool> = anchors.iter().rev().map(|a| seen.insert(a.name.as_str())).collect();
    lasts.reverse();
    lasts
}

/// `v` rounded half up, as fontTools' `otRound`.
fn ot_round(v: f64) -> f64 {
    (v + 0.5).floor()
}

/// A weight that is one (within rounding).
fn is_one(w: f64) -> bool {
    (w - 1.0).abs() <= WEIGHT_EPSILON
}

/// `layers` combined with `weights`; `None` when they are not compatible. A source with weight
/// one and all others zero is copied. The others are combined as the outline has them
/// ([`Layer::resolved`]). With `round`, the width, coordinates, component positions
/// and anchors are rounded as fontmake rounds an instance's glyphs; scales, angles, smart
/// values and stroke values ([`stroke::blend`]) are not.
fn combine(layers: &[&Layer], weights: &Weights, round: bool, issues: &mut stroke::Issues) -> Result<Option<Layer>, InterpError> {
    if weights.x.len() != layers.len() || weights.y.len() != layers.len() {
        return Err(InterpError::Variation(VariationError::BadValues));
    }
    let only = |w: &[f64]| {
        let ones: Vec<usize> = w.iter().enumerate().filter(|(_, v)| is_one(**v)).map(|(i, _)| i).collect();
        (ones.len() == 1 && w.iter().filter(|v| v.abs() > WEIGHT_EPSILON).count() == 1).then(|| ones.first().copied()).flatten()
    };
    if let (Some(i), Some(j)) = (only(&weights.x), only(&weights.y))
        && i == j
        && let Some(l) = layers.get(i)
    {
        return Ok(Some(Layer::clone(l)));
    }
    // A source without a weight here has no say: neither its shapes nor its anchors count.
    let weighs = |k: usize| [&weights.x, &weights.y].iter().any(|w| w.get(k).is_some_and(|v| *v != 0.0));
    let kept: Vec<usize> = (0..layers.len()).filter(|&k| weighs(k)).collect();
    let pick = |w: &[f64]| kept.iter().filter_map(|&k| w.get(k).copied()).collect::<Vec<f64>>();
    let (used, used_weights) =
        (kept.iter().filter_map(|&k| layers.get(k).copied()).collect::<Vec<&Layer>>(), Weights { x: pick(&weights.x), y: pick(&weights.y) });
    let (layers, weights) = if used.is_empty() { (layers, weights) } else { (used.as_slice(), &used_weights) };
    let resolved: Vec<Cow<Layer>> = layers.iter().map(|l| l.resolved()).collect();
    let layers: Vec<&Layer> = resolved.iter().map(|l| &**l).collect();
    let layers = layers.as_slice();
    let Some(plan) = plan(layers) else { return Ok(None) };
    let heaviest = weights.x.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).map_or(0, |(i, _)| i);
    let Some(template) = layers.get(heaviest) else { return Ok(None) };
    let mut sum: Vec<(f64, bool)> = Vec::new();
    let mut scratch: Vec<(f64, bool)> = Vec::new();
    for (k, layer) in layers.iter().enumerate() {
        let (wx, wy) = (weights.x.get(k).copied().unwrap_or(0.0), weights.y.get(k).copied().unwrap_or(0.0));
        if wx == 0.0 && wy == 0.0 {
            continue;
        }
        scratch.clear();
        numbers(layer, &plan, &mut scratch)?;
        if sum.is_empty() {
            sum = scratch.iter().map(|&(v, vertical)| (v * if vertical { wy } else { wx }, vertical)).collect();
        } else if scratch.len() != sum.len() {
            return Ok(None);
        } else {
            for (s, &(v, vertical)) in sum.iter_mut().zip(&scratch) {
                s.0 += v * if vertical { wy } else { wx };
            }
        }
    }
    if sum.is_empty() {
        numbers(template, &plan, &mut sum)?;
        sum.iter_mut().for_each(|s| s.0 = 0.0);
    }
    if let Some((v, _)) = sum.iter().find(|(v, _)| !v.is_finite() || v.abs() > MAX_COORDINATE) {
        return Err(InterpError::BadNumber { what: format!("the interpolated value {v}") });
    }
    let mut out = Layer::clone(template);
    let mut values = sum.into_iter().map(|(v, _)| v);
    let mut next = || values.next().unwrap_or(0.0);
    let r = |v: f64| if round { ot_round(v) } else { v };
    out.width = r(next());
    if plan.vert_width {
        out.info.vert_width = Some(r(next()));
    }
    if plan.vert_origin {
        out.info.vert_origin = Some(r(next()));
    }
    for (shape, how) in out.shapes.iter_mut().zip(&plan.components) {
        match (shape, how) {
            (Shape::Path(p), _) => {
                for n in p.from_start_mut() {
                    n.x = r(next());
                    n.y = r(next());
                }
            }
            (Shape::Component(c), Some((same_frame, smart))) => {
                if *same_frame {
                    if let Transform::Decomposed { pos, .. } = &mut c.transform {
                        *pos = (r(next()), r(next()));
                    }
                } else {
                    let [xx, yx, xy, yy] = [next(), next(), next(), next()];
                    c.transform = Transform::Matrix([xx, yx, xy, yy, r(next()), r(next())]);
                }
                for name in smart {
                    let v = next();
                    if let Some(s) = c.info.smart_values.iter_mut().find(|s| &s.property == name) {
                        s.value = v;
                    }
                }
            }
            _ => {}
        }
    }
    // Of two anchors of one name the last counts, as in the mark writer: the numbers are its, and the result has no
    // other.
    issues.doubled_anchors |= layers.iter().any(|l| last_of_name(&l.anchors).contains(&false));
    let mut lasts = last_of_name(&out.anchors).into_iter();
    out.anchors.retain(|_| lasts.next().unwrap_or(true));
    for name in &plan.anchors {
        let (x, y) = (r(next()), r(next()));
        if let Some(a) = out.anchors.iter_mut().find(|a| &a.name == name) {
            a.x = x;
            a.y = y;
        }
    }
    stroke::blend(layers, &weights.x, &weights.y, &mut out, issues);
    combine_extras(layers, weights, round, &mut out);
    Ok(Some(out))
}

/// The guides, numeric hints and annotations of `out` (a copy of the template layer) moved to
/// `layers` combined with `weights`. A named guide matches the guide of that name in each layer,
/// guides sharing a name in their order; unnamed guides, hints and annotations match by index, and
/// only when every weighted layer has as many. A hint interpolates its `place` numbers when every
/// layer's hint has the same kind, direction and number of them; an annotation its position and
/// width when the kinds agree. Whatever does not match keeps the template's values, so the layers
/// stay compatible however these differ.
fn combine_extras(layers: &[&Layer], weights: &Weights, round: bool, out: &mut Layer) {
    let active: Vec<(&Layer, f64, f64)> = layers
        .iter()
        .enumerate()
        .filter_map(|(k, l)| {
            let (wx, wy) = (weights.x.get(k).copied().unwrap_or(0.0), weights.y.get(k).copied().unwrap_or(0.0));
            (wx != 0.0 || wy != 0.0).then_some((*l, wx, wy))
        })
        .collect();
    if active.is_empty() {
        return;
    }
    let r = |v: f64| if round { ot_round(v) } else { v };

    let guide_count = out.info.guides.len();
    if guide_count > 0 && guide_count <= MAX_LAYER_NUMBERS {
        let same_count = active.iter().all(|(l, ..)| l.info.guides.len() == guide_count);
        let named: Vec<HashMap<(&str, usize), &glyphcraft_model::Guide>> = active
            .iter()
            .map(|(l, ..)| {
                let guides = l.info.guides.iter().take(MAX_LAYER_NUMBERS);
                guides.zip(name_places(&l.info.guides)).filter_map(|(g, at)| Some(((g.name.as_deref()?, at), g))).collect()
            })
            .collect();
        let places = name_places(&out.info.guides);
        let moved: Vec<Option<(f64, f64)>> = out
            .info
            .guides
            .iter()
            .enumerate()
            .map(|(i, g)| {
                let pick = |k: usize, l: &Layer| -> Option<(f64, f64)> {
                    let other = match &g.name {
                        Some(n) => named.get(k).and_then(|m| m.get(&(n.as_str(), places.get(i).copied()?)).copied()),
                        None if same_count => l.info.guides.get(i),
                        None => None,
                    };
                    other.map(|o| (o.x, o.y))
                };
                let x = sum_over(&active, false, |k, l| pick(k, l).map(|p| p.0))?;
                let y = sum_over(&active, true, |k, l| pick(k, l).map(|p| p.1))?;
                Some((r(x), r(y)))
            })
            .collect();
        if moved.iter().any(Option::is_some) {
            for (g, m) in out.info.guides.iter_mut().zip(moved) {
                if let Some((x, y)) = m {
                    g.x = x;
                    g.y = y;
                }
            }
        }
    }

    let hint_count = out.info.hints.len();
    if hint_count > 0 && hint_count <= MAX_LAYER_NUMBERS && active.iter().all(|(l, ..)| l.info.hints.len() == hint_count) {
        let placed: Vec<Option<Vec<Value>>> = out
            .info
            .hints
            .iter()
            .enumerate()
            .map(|(i, h)| {
                let (place, vertical) = hint_place(h)?;
                let len = place.len();
                let mut items = Vec::with_capacity(len);
                for j in 0..len {
                    let mut whole = true;
                    let sum = sum_over(&active, vertical, |_, l| {
                        let other = l.info.hints.get(i)?;
                        if other.kind() != h.kind() {
                            return None;
                        }
                        let (p, v) = hint_place(other)?;
                        if v != vertical || p.len() != len {
                            return None;
                        }
                        let n = p.get(j)?.as_num()?;
                        whole &= matches!(n, glyphcraft_model::plist::Num::Int(_));
                        Some(n.as_f64())
                    })?;
                    #[allow(clippy::cast_possible_truncation)]
                    let number = if whole { Number::int(ot_round(sum) as i64) } else { Number::float(r(sum))? };
                    items.push(Value::Number(number));
                }
                Some(items)
            })
            .collect();
        if placed.iter().any(Option::is_some) {
            for (h, p) in out.info.hints.iter_mut().zip(placed) {
                if let (Some(items), Value::Dict(d)) = (p, &mut h.value)
                    && let Some(Value::Array(a)) = d.get_mut("place")
                {
                    a.items = items;
                }
            }
        }
    }

    let note_count = out.info.annotations.len();
    if note_count > 0 && note_count <= MAX_LAYER_NUMBERS && active.iter().all(|(l, ..)| l.info.annotations.len() == note_count) {
        let moved: Vec<Option<(f64, f64, f64)>> = out
            .info
            .annotations
            .iter()
            .enumerate()
            .map(|(i, a)| {
                let pick = |l: &Layer| l.info.annotations.get(i).filter(|o| o.kind == a.kind).map(|o| (o.x, o.y, o.width));
                let x = sum_over(&active, false, |_, l| pick(l).map(|p| p.0))?;
                let y = sum_over(&active, true, |_, l| pick(l).map(|p| p.1))?;
                let width = sum_over(&active, false, |_, l| pick(l).map(|p| p.2))?;
                Some((r(x), r(y), r(width)))
            })
            .collect();
        if moved.iter().any(Option::is_some) {
            for (a, m) in out.info.annotations.iter_mut().zip(moved) {
                if let Some((x, y, width)) = m {
                    a.x = x;
                    a.y = y;
                    a.width = width;
                }
            }
        }
    }
}

/// For each guide, how many guides before it have its name.
fn name_places(guides: &[glyphcraft_model::Guide]) -> Vec<usize> {
    let mut seen: HashMap<Option<&str>, usize> = HashMap::new();
    guides
        .iter()
        .map(|g| {
            let count = seen.entry(g.name.as_deref()).or_default();
            let at = *count;
            *count += 1;
            at
        })
        .collect()
}

/// `Σ weight · value` over `active` (each layer with its x and y weight), the y weights for a
/// vertical value; `None` when a layer has no value or the sum is no usable coordinate. `value`
/// gets each layer's position in `active`.
fn sum_over<'l>(active: &[(&'l Layer, f64, f64)], vertical: bool, mut value: impl FnMut(usize, &'l Layer) -> Option<f64>) -> Option<f64> {
    let mut sum = 0.0;
    for (k, &(l, wx, wy)) in active.iter().enumerate() {
        sum += if vertical { wy } else { wx } * value(k, l)?;
    }
    (sum.is_finite() && sum.abs() <= MAX_COORDINATE).then_some(sum)
}

/// A hint's `place` numbers (at most four), and whether they are measured vertically: a
/// horizontal stem or a ghost hint. `None` for a hint without numbers in `place`.
fn hint_place(hint: &glyphcraft_model::Hint) -> Option<(&[Value], bool)> {
    let d = hint.value.as_dict()?;
    let items = d.get("place")?.as_array()?.items.as_slice();
    if items.is_empty() || items.len() > 4 || items.iter().any(|v| v.as_num().is_none()) {
        return None;
    }
    let flag = |v: &Value| v.as_bool().unwrap_or_else(|| v.as_num().is_some_and(|n| n.as_f64() != 0.0));
    let ghost = d.get("type").is_some_and(|t| {
        matches!(t.as_str(), Some("TopGhost" | "BottomGhost")) || t.as_num().is_some_and(|n| n.as_f64() == 1.0 || n.as_f64() == -1.0)
    });
    Some((items, ghost || d.get("horizontal").is_some_and(flag)))
}

/// `Σ weight · value` over the masters with a weight; `None` when a weighted master has no value.
fn weighted(weights: &[(String, f64)], mut value: impl FnMut(&str) -> Option<f64>) -> Option<f64> {
    let mut sum = 0.0;
    for (id, w) in weights {
        if *w == 0.0 {
            continue;
        }
        sum += w * value(id)?;
    }
    (sum.is_finite() && sum.abs() <= MAX_COORDINATE).then_some(sum)
}

/// The master of `font` an instance interpolated at `location` takes everything from that does not
/// interpolate: its parameters, properties, user data and the number of its zones. It is the
/// master at `location`; away from the masters it is `origin`, the origin master, and so it is for
/// a source of the UFO family, whose instances take only numbers from the other masters, as
/// fontmake's instancer does.
pub fn values_master<'f>(font: &'f Font, origin: &'f Master, location: &[f64]) -> &'f Master {
    if glyphcraft_model::is_ufo_family(font.source.format) { origin } else { font.master_at(location).unwrap_or(origin) }
}

/// The instance font's master: the [`values_master`] with every value that is a number on each
/// weighted master interpolated, at the instance's location and with the id of `origin`, which
/// the layers name. Alignment zones, Family Alignment Zones and lists of blue values or stem
/// widths whose number differs between the weighted masters stay the values master's, with a note
/// in `notes`. `inst`: the instance at `location`, when there is one.
fn interpolate_master(
    font: &Font,
    origin: &Master,
    weights: &MasterWeights,
    location: &[f64],
    inst: Option<&glyphcraft_model::Instance>,
    notes: &mut Vec<String>,
) -> Result<Master, InterpError> {
    let masters: HashMap<&str, &Master> = font.masters.iter().map(|m| (m.id.as_str(), m)).collect();
    let get = |id: &str| masters.get(id).copied();
    let base = values_master(font, origin, location);
    let mut out = base.clone();
    out.id.clone_from(&origin.id);
    out.location = font.axes.at(location.iter().copied());
    let beyond = base.metric_values.keys().copied().filter(|metric| font.metrics.place(*metric).is_none());
    let metrics: Vec<MetricId> = font.metrics.iter().map(|def| def.id).chain(beyond).collect();
    for metric in metrics {
        let value = |id: &str| get(id).map(|m| m.metric_values.on(metric).copied().unwrap_or_default());
        let mut mv = base.metric_values.on(metric).copied().unwrap_or_default();
        if let Some(pos) = weighted(&weights.y, |id| value(id).map(|v| v.pos)) {
            mv.pos = pos;
        }
        if let Some(over) = weighted(&weights.y, |id| value(id).map(|v| v.over)) {
            mv.over = over;
        }
        out.metric_values.set(metric, mv);
    }
    let beyond = base.stem_values.keys().copied().filter(|stem| font.stems.place(*stem).is_none());
    let stems: Vec<StemId> = font.stems.iter().map(|def| def.id).chain(beyond).collect();
    for stem in stems {
        // A horizontal stem is measured vertically.
        let horizontal = font.stems.iter().any(|s| s.id == stem && s.horizontal);
        let w = if horizontal { &weights.y } else { &weights.x };
        if let Some(sum) = weighted(w, |id| get(id).and_then(|m| m.stem_values.on(stem).copied())) {
            out.stem_values.set(stem, sum);
        }
    }
    let beyond = base.number_values.keys().copied().filter(|number| font.numbers.place(*number).is_none());
    let numbers: Vec<NumberId> = font.numbers.iter().map(|def| def.id).chain(beyond).collect();
    for number in numbers {
        if let Some(sum) = weighted(&weights.x, |id| get(id).and_then(|m| m.number_values.on(number).copied())) {
            out.number_values.set(number, sum);
        }
    }
    let zone_count = base.zones.len();
    let same_zones = weights.y.iter().filter(|(_, w)| *w != 0.0).all(|(id, _)| get(id).is_some_and(|m| m.zones.len() == zone_count));
    if !same_zones {
        let differing: Vec<String> = weights
            .y
            .iter()
            .filter(|(_, w)| *w != 0.0)
            .filter_map(|(id, _)| get(id))
            .filter(|m| m.zones.len() != zone_count)
            .map(|m| format!("`{}` has {}", font.master_label(m), m.zones.len()))
            .collect();
        if !differing.is_empty() {
            notes.push(format!(
                "the masters' alignment zones differ in number (`{}` has {zone_count}, {}), so the instance keeps the zones of `{}`",
                font.master_label(base),
                differing.join(", "),
                font.master_label(base)
            ));
        }
    }
    if same_zones {
        for (i, z) in out.zones.iter_mut().enumerate() {
            let zone = |id: &str| get(id).and_then(|m| m.zones.get(i).copied());
            if let (Some(pos), Some(size)) = (weighted(&weights.y, |id| zone(id).map(|z| z.pos)), weighted(&weights.y, |id| zone(id).map(|z| z.size)))
            {
                z.pos = pos;
                z.size = size;
            }
        }
    }
    out.params = interpolate_params(&base.params, &weights.x, |id| get(id).map(|m| &m.params));
    out.params.remove(STYLE_FLAGS);
    interpolate_family_zones(font, &mut out.params, base, &weights.y, get, notes);
    interpolate_hint_lists(font, &mut out.params, base, weights, get, notes);
    // The masters' Axis Location parameters map design to user coordinates; the one master left
    // carries the instance's user location, read through the whole font's map (its own where the
    // map leaves the instance out).
    if crate::params::axis_location(&base.params)?.is_some() {
        let entries: Vec<crate::params::AxisLocationEntry> = font
            .axes
            .iter()
            .enumerate()
            .map(|(i, a)| crate::params::AxisLocationEntry {
                axis: a.name.clone(),
                location: match inst {
                    Some(inst) => glyphcraft_model::axes::instance_axis_value(font, i, inst),
                    None => glyphcraft_model::axes::mapping(font, i).to_user(glyphcraft_model::axes::design_value(location, i)),
                },
            })
            .collect();
        out.params = crate::params::set_axis_location(&out.params, &entries)?;
    }
    Ok(out)
}

/// The master parameter holding a family's zones: (position, size) pairs, `{position, size}`
/// strings or dictionaries with `pos` (or `position`) and `size`.
const FAMILY_ZONES: &str = "Family Alignment Zones";

/// The most Family Alignment Zones read from one master; a longer list is not interpolated.
const MAX_FAMILY_ZONES: usize = 64;

/// A zone of a zone list: its position and size.
fn zone_numbers(v: &Value) -> Option<(f64, f64)> {
    // The reference's format writes a number below zero as text inside a parameter.
    let number = |v: &Value| match v {
        Value::String(s) => s.as_str().trim().parse::<f64>().ok(),
        v => v.as_num().map(|n| n.as_f64()),
    };
    let (p, s) = match v {
        Value::Array(a) => match a.items.as_slice() {
            [p, s] => (number(p)?, number(s)?),
            _ => return None,
        },
        Value::Dict(d) => (number(d.get("pos").or_else(|| d.get("position"))?)?, number(d.get("size")?)?),
        Value::String(t) => {
            let inner = t.as_str().trim().strip_prefix('{')?.strip_suffix('}')?;
            let (p, s) = inner.split_once(',')?;
            (p.trim().parse::<f64>().ok()?, s.trim().parse::<f64>().ok()?)
        }
        _ => return None,
    };
    (p.is_finite() && s.is_finite()).then_some((p, s))
}

/// A master's Family Alignment Zones, when it states a list that can be read.
fn family_zones(m: &Master) -> Option<Vec<(f64, f64)>> {
    let items = &m.params.0.iter().find(|p| !p.disabled && p.name == FAMILY_ZONES)?.value.as_array()?.items;
    if items.len() > MAX_FAMILY_ZONES {
        return None;
    }
    items.iter().map(zone_numbers).collect()
}

/// A number written whole when it is whole.
#[allow(clippy::cast_possible_truncation)]
fn plist_number(v: f64) -> Option<Number> {
    if v.fract() == 0.0 && v.abs() <= MAX_COORDINATE { Some(Number::int(v as i64)) } else { Number::float(v) }
}

/// `params` (those of `origin`, the [`values_master`], in the instance) with the Family Alignment Zones of the
/// weighted masters interpolated with the vertical `weights`, zone by zone, each kept in the form
/// it is written in. When a weighted master states a different number of zones, or none, those of
/// `origin` stay, with a note naming the masters.
fn interpolate_family_zones<'a>(
    font: &Font,
    params: &mut Params,
    origin: &Master,
    weights: &[(String, f64)],
    get: impl Fn(&str) -> Option<&'a Master>,
    notes: &mut Vec<String>,
) {
    let Some(own) = family_zones(origin) else { return };
    let mut lists: Vec<(Vec<(f64, f64)>, f64)> = Vec::new();
    let mut differing: Vec<String> = Vec::new();
    for (id, w) in weights.iter().filter(|(_, w)| *w != 0.0) {
        let Some(m) = get(id) else { return };
        match family_zones(m) {
            Some(list) if list.len() == own.len() => lists.push((list, *w)),
            Some(list) => differing.push(format!("`{}` has {}", font.master_label(m), list.len())),
            None => differing.push(format!("`{}` has none that can be read", font.master_label(m))),
        }
    }
    if !differing.is_empty() {
        notes.push(format!(
            "the masters' Family Alignment Zones differ (`{}` has {}, {}), so the instance keeps those of `{}`",
            font.master_label(origin),
            own.len(),
            differing.join(", "),
            font.master_label(origin)
        ));
        return;
    }
    let mut zones: Vec<(f64, f64)> = Vec::with_capacity(own.len());
    for i in 0..own.len() {
        let (mut p, mut s) = (0.0, 0.0);
        for (list, w) in &lists {
            let Some(&(lp, ls)) = list.get(i) else { return };
            p += w * lp;
            s += w * ls;
        }
        if !(p.is_finite() && s.is_finite() && p.abs() <= MAX_COORDINATE && s.abs() <= MAX_COORDINATE) {
            return;
        }
        zones.push((p, s));
    }
    let Some(param) = params.0.iter_mut().find(|p| !p.disabled && p.name == FAMILY_ZONES) else { return };
    let Value::Array(a) = &mut param.value else { return };
    for (item, (p, s)) in a.items.iter_mut().zip(zones) {
        let (Some(pn), Some(sn)) = (plist_number(p), plist_number(s)) else { continue };
        match item {
            Value::Array(pair) => pair.items = vec![Value::Number(pn), Value::Number(sn)],
            Value::Dict(d) => {
                let key = if d.get("pos").is_some() { "pos" } else { "position" };
                d.insert(key, Value::Number(pn));
                d.insert("size", Value::Number(sn));
            }
            Value::String(t) => *t = format!("{{{p}, {s}}}").into(),
            _ => {}
        }
    }
}

/// The list `name` of [`HINT_LISTS`] as an export of master `m` reads it, and whether a parameter
/// states it: the master's or else the font's, or what the master's alignment zones or stems say. A
/// layer source has those of its UFO ([`Font::hint_list_master`]).
fn hint_list_of(font: &Font, m: &Master, name: &str) -> (Vec<f64>, bool) {
    let m = font.hint_list_master(m, name);
    let (zones, stems_h, stems_v) = (font.alignment_zones(m), font.stem_widths(m, true), font.stem_widths(m, false));
    let of = |params: &Params| -> Vec<Param> { params.0.iter().filter(|p| !p.disabled && p.name == name).cloned().collect() };
    let mut rows = of(&m.params);
    if rows.is_empty() {
        rows = of(&font.info.params);
    }
    let stated = rows.iter().find(|p| !replaces_as_written(p, &zones, &stems_h, &stems_v)).and_then(|p| hint_list(name, &p.value));
    if let Some(list) = stated {
        return (list, true);
    }
    let own = match name {
        "postscriptBlueValues" => blue_values(&zones).0,
        "postscriptOtherBlues" => blue_values(&zones).1,
        "postscriptStemSnapH" => stems_h,
        _ => stems_v,
    };
    // Stems that are all 0 are not set.
    (if own.iter().all(|v| *v == 0.0) { Vec::new() } else { own }, false)
}

/// Where the origin master or a weighted one has one of [`HINT_LISTS`] as a parameter, `params` (the
/// origin's, in the instance) gets that list interpolated over what each weighted master exports,
/// number by number, as fontMath does (mathInfo.py, MIT License). Where no weighted master states the
/// list, the instance's zones or stems apply. Where the lists differ in length, the origin's stays,
/// or its zones or stems when it states none, with a note.
fn interpolate_hint_lists<'a>(
    font: &Font,
    params: &mut Params,
    origin: &Master,
    weights: &MasterWeights,
    get: impl Fn(&str) -> Option<&'a Master>,
    notes: &mut Vec<String>,
) {
    if !glyphcraft_model::is_ufo_family(font.source.format) {
        return;
    }
    for name in HINT_LISTS {
        // The widths of vertical stems are measured horizontally.
        let weights = if name == "postscriptStemSnapV" { &weights.x } else { &weights.y };
        let used: Vec<(&Master, f64)> = weights.iter().filter(|(_, w)| *w != 0.0).filter_map(|(id, w)| Some((get(id)?, *w))).collect();
        let has = |m: &Master| font.hint_list_master(m, name).params.0.iter().any(|p| !p.disabled && p.name == name);
        if used.is_empty() || !(has(origin) || used.iter().any(|(m, _)| has(m))) {
            continue;
        }
        let lists: Vec<(Vec<f64>, bool)> = used.iter().map(|(m, _)| hint_list_of(font, m, name)).collect();
        let mut wanted = None;
        if lists.iter().any(|(_, stated)| *stated) {
            let len = lists.first().map_or(0, |(l, _)| l.len());
            if lists.iter().all(|(l, _)| l.len() == len) {
                // Whole numbers on every master stay whole.
                let whole = lists.iter().all(|(l, _)| l.iter().all(|v| v.fract() == 0.0));
                wanted = (0..len)
                    .map(|i| {
                        let sum: f64 = lists.iter().zip(&used).map(|((l, _), (_, w))| l.get(i).copied().unwrap_or_default() * w).sum();
                        let sum = if whole { ot_round(sum) } else { sum };
                        (sum.is_finite() && sum.abs() <= MAX_COORDINATE).then(|| plist_number(sum)).flatten()
                    })
                    .collect::<Option<Vec<Number>>>();
            }
            if wanted.is_none() {
                let (own, stated) = hint_list_of(font, origin, name);
                let counts: Vec<String> =
                    used.iter().zip(&lists).map(|((m, _), (l, _))| format!("`{}` has {}", font.master_label(m), l.len())).collect();
                notes.push(format!(
                    "the masters' `{name}` lists cannot be interpolated ({}), so the instance has {} of `{}`",
                    counts.join(", "),
                    if stated { "the list" } else { "the alignment zones or stems" },
                    font.master_label(origin)
                ));
                if stated {
                    wanted = own.into_iter().map(plist_number).collect();
                }
            }
        }
        params.0.retain(|p| p.disabled || p.name != name);
        if let Some(list) = wanted {
            let items = list.into_iter().map(Value::Number).collect();
            let mut param = Param::new(name, Value::Array(Array { items, ..Default::default() }));
            param.mark_hint_list();
            params.0.push(param);
        }
    }
}

/// Numbers [`ufo_instance_info`] does not interpolate. The font-information ones fontMath leaves
/// alone: ufo2ft copies them from the default source. Scale to UPM is no font information but the
/// size an export scales to: a master without one is not one of size 0, and the font's counts
/// where the origin master has none.
const NOT_INTERPOLATED: [&str; 7] =
    ["postscriptWindowsCharacterSet", "year", "postscriptUniqueID", "macintoshFONDFamilyID", "woffMajorVersion", "woffMinorVersion", "Scale to UPM"];

/// Whether [`ufo_instance_info`] interpolates the number `name`: not one of [`NOT_INTERPOLATED`], nor a flag of
/// `openTypeOS2Selection`, a list of bits that ufo2ft copies from the default source as well.
fn is_interpolated(name: &str) -> bool {
    !NOT_INTERPOLATED.contains(&name) && !is_list_part(name)
}

/// The font information of a UFO-family source's instance (`out`, whose one master is `master`):
/// each number of the font's information that a master does not set itself is interpolated over
/// the masters, each master taking the font's value where it has none (a designspace's masters
/// hold only what differs from the default source), into the master's parameters. Unless the
/// source has one master and the instance sits at it, the names of one style go
/// ([`glyphcraft_model::strip_instance_info`]).
fn ufo_instance_info(font: &Font, location: &[f64], weights: &[(String, f64)], out: &mut Font, master: &mut Master) {
    let weighted_masters = weights.iter().filter(|(_, w)| *w != 0.0).filter_map(|(id, _)| font.masters.iter().find(|m| m.id == *id));
    let lists: HashMap<&str, HashMap<Cow<'_, str>, &Param>> = weighted_masters.map(|m| (m.id.as_str(), by_name(&m.params))).collect();
    let of = |id: &str, name: &str| lists.get(id).and_then(|l| l.get(name)).and_then(|p| p.value.as_num());
    let own_names = by_name(&font.info.params);
    // What the master states, by catalogue name.
    let mut stated: HashSet<String> = by_name(&master.params).into_keys().map(Cow::into_owned).collect();
    for p in font.info.params.0.iter().filter(|p| !p.disabled && is_interpolated(&p.name)) {
        let Value::Number(own) = &p.value else { continue };
        let name = catalogue_name(&p.name);
        // The font's short name wins over another spelling beside it.
        if stated.contains(&*name) || (p.name != name && own_names.get(&name).is_some_and(|q| q.name == name)) {
            continue;
        }
        let mut whole = true;
        let sum = weighted(weights, |id| {
            let n = of(id, &name).unwrap_or_else(|| own.value());
            whole &= matches!(n, glyphcraft_model::plist::Num::Int(_));
            Some(n.as_f64())
        });
        let Some(sum) = sum else { continue };
        #[allow(clippy::cast_possible_truncation)]
        let number = if whole { Some(Number::int(ot_round(sum) as i64)) } else { Number::float(sum) };
        if let Some(n) = number.filter(|n| n.value().as_f64() != own.value().as_f64()) {
            master.params.0.push(Param::new(p.name.clone(), Value::Number(n)));
            stated.insert(name.into_owned());
        }
    }
    // A number the font does not set and only some masters do: fontMath counts it as 0 where
    // a master lacks it, so the instance has it wherever a weighted master sets it.
    let mut names: Vec<Cow<'_, str>> = Vec::new();
    let mut listed: HashSet<Cow<'_, str>> = HashSet::new();
    for (id, _) in weights.iter().filter(|(_, w)| *w != 0.0) {
        let Some(m) = font.masters.iter().find(|m| m.id == *id) else { continue };
        for p in m.params.0.iter().filter(|p| !p.disabled && matches!(p.value, Value::Number(_))) {
            let name = catalogue_name(&p.name);
            if listed.insert(name.clone()) {
                names.push(name);
            }
        }
    }
    let mut replaced: HashSet<&str> = HashSet::new();
    let mut interpolated: Vec<Param> = Vec::new();
    for name in names.iter().map(|n| &**n) {
        if !is_interpolated(name) || MASTER_LINKS.contains(&name) || own_names.contains_key(name) {
            continue;
        }
        let mut whole = true;
        let sum = weighted(weights, |id| {
            Some(of(id, name).map_or(0.0, |n| {
                whole &= matches!(n, glyphcraft_model::plist::Num::Int(_));
                n.as_f64()
            }))
        });
        let Some(sum) = sum else { continue };
        #[allow(clippy::cast_possible_truncation)]
        let number = if whole { Some(Number::int(ot_round(sum) as i64)) } else { Number::float(sum) };
        replaced.insert(name);
        // A class of 0 is not a class: the instance has none, as ufoLib2 refuses it.
        let class = matches!(name, "weightClass" | "widthClass" | "openTypeOS2WeightClass" | "openTypeOS2WidthClass");
        if let Some(n) = number.filter(|n| !(class && n.value().as_f64() < 1.0)) {
            interpolated.push(Param::new(name.to_string(), Value::Number(n)));
        }
    }
    master.params.0.retain(|p| !replaced.contains(&*catalogue_name(&p.name)));
    master.params.0.append(&mut interpolated);
    if font.masters.len() == 1 && font.master_at(location).is_some() {
        return;
    }
    let info = Arc::make_mut(&mut out.info);
    use glyphcraft_model::ufo_instance::PANOSE;
    let panose = glyphcraft_model::ufo_instance::shared_panose(font, font.info.params.get_spelled(PANOSE).is_some());
    info.params.0.retain(|p| catalogue_name(&p.name) != PANOSE);
    master.params.0.retain(|p| catalogue_name(&p.name) != PANOSE);
    if let Some(digits) = panose {
        master.params.set(PANOSE, digits);
    }
    glyphcraft_model::strip_instance_info(&mut info.properties, &mut info.params, false);
    glyphcraft_model::strip_instance_info(&mut master.properties, &mut master.params, false);
}

/// `params` with each parameter that is a number, or a list of numbers of one length, on every
/// weighted master interpolated; the rest as they are, the code pages and the bits of `fsSelection` too, which are
/// lists of what a font has. Parameters linking to another master are dropped.
fn interpolate_params<'a>(params: &Params, weights: &[(String, f64)], of: impl Fn(&str) -> Option<&'a Params>) -> Params {
    let lists: HashMap<&str, HashMap<Cow<'_, str>, &Param>> =
        weights.iter().filter(|(_, w)| *w != 0.0).filter_map(|(id, _)| Some((id.as_str(), by_name(of(id)?)))).collect();
    let find = |id: &str, name: &str| lists.get(id).and_then(|l| l.get(&*catalogue_name(name))).map(|p| &p.value);
    let mut out = params.clone();
    out.0.retain(|p| !MASTER_LINKS.contains(&p.name.as_str()));
    for p in out.0.iter_mut().filter(|p| !p.disabled && !is_list_part(&catalogue_name(&p.name))) {
        match &mut p.value {
            Value::Number(n) => {
                // Whole numbers on every master stay whole, rounded as fontmake rounds them.
                let mut whole = true;
                let sum = weighted(weights, |id| {
                    let n = find(id, &p.name).and_then(Value::as_num)?;
                    whole &= matches!(n, glyphcraft_model::plist::Num::Int(_));
                    Some(n.as_f64())
                });
                if let Some(sum) = sum {
                    #[allow(clippy::cast_possible_truncation)]
                    let number = if whole { Some(Number::int(ot_round(sum) as i64)) } else { Number::float(sum) };
                    if let Some(number) = number {
                        *n = number;
                    }
                }
            }
            Value::Array(Array { items, .. }) if !items.is_empty() && items.iter().all(|v| v.as_num().is_some()) => {
                let len = items.len();
                // As above: a list of whole numbers (zones) stays one.
                let whole = weights.iter().filter(|(_, w)| *w != 0.0).all(|(id, _)| {
                    let list = find(id, &p.name).and_then(Value::as_array);
                    list.is_some_and(|a| a.items.iter().all(|v| matches!(v.as_num(), Some(glyphcraft_model::plist::Num::Int(_)))))
                });
                #[allow(clippy::cast_possible_truncation)]
                let number = |sum: f64| if whole { Some(Number::int(ot_round(sum) as i64)) } else { Number::float(sum) };
                let element = |id: &str, i: usize| {
                    find(id, &p.name)
                        .and_then(Value::as_array)
                        .filter(|a| a.items.len() == len)
                        .and_then(|a| a.items.get(i))
                        .and_then(Value::as_num)
                        .map(|n| n.as_f64())
                };
                let sums: Option<Vec<Number>> = (0..len).map(|i| weighted(weights, |id| element(id, i)).and_then(number)).collect();
                if let Some(sums) = sums {
                    for (item, n) in items.iter_mut().zip(sums) {
                        *item = Value::Number(n);
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// One master's kerning: (first, second) in the reference's spelling → value.
type PairValues = HashMap<(String, String), f64>;

/// A master's kerning groups for the pairs of one direction: glyph → the stored side of its group
/// (`@MMK_L_n`), for first sides and for second sides. A master read from its own UFO keeps that
/// file's groups; others use the glyphs' groups.
struct Groups {
    first: HashMap<String, String>,
    second: HashMap<String, String>,
}

/// The direction of a kerning table, which decides the groups its two sides name.
#[derive(Clone, Copy, PartialEq, Eq)]
enum PairDirection {
    /// First sides by their right group (`@MMK_L_`), second sides by their left group (`@MMK_R_`).
    LeftToRight,
    /// First sides by their left group, second sides by their right group.
    RightToLeft,
    /// The upper glyph by its bottom group (`@MMK_T_`), the lower one by its top group (`@MMK_B_`).
    Vertical,
}

fn side_groups(font: &Font, master: Option<&Master>, direction: PairDirection) -> Groups {
    if direction == PairDirection::Vertical {
        let side = |prefix: &str, group: fn(&Glyph) -> Option<&String>| -> HashMap<String, String> {
            font.glyphs.iter().filter_map(|g| Some((g.name.clone(), format!("{prefix}{}", group(g)?)))).collect()
        };
        return Groups { first: side("@MMK_T_", |g| g.kern_groups.bottom.as_ref()), second: side("@MMK_B_", |g| g.kern_groups.top.as_ref()) };
    }
    let KernGroups { first, second } = groups_of(font, master);
    let stored = |map: HashMap<String, String>, prefix: &str| -> HashMap<String, String> {
        map.into_iter().map(|(glyph, group)| (glyph, format!("{prefix}{group}"))).collect()
    };
    let (right, left) = (stored(first, "@MMK_L_"), stored(second, "@MMK_R_"));
    match direction {
        PairDirection::RightToLeft => Groups { first: left, second: right },
        _ => Groups { first: right, second: left },
    }
}

/// The kerning groups of a master's `groups.plist` as read; `None` without that file. The right
/// groups are `first`.
pub(crate) fn file_groups(master: &Master) -> Option<KernGroups> {
    let dict = master.extra.get(Family::Ufo, UFO_GROUPS).and_then(Value::as_dict)?;
    let mut out = KernGroups::default();
    for (name, members) in &dict.entries {
        let name = name.as_str();
        let (map, group) = match (name.strip_prefix("public.kern1."), name.strip_prefix("public.kern2.")) {
            (Some(g), _) => (&mut out.first, g),
            (_, Some(g)) => (&mut out.second, g),
            _ => continue,
        };
        for m in members.as_array().map(|a| a.items.as_slice()).unwrap_or_default() {
            if let Some(glyph) = m.as_str() {
                map.entry(glyph.to_string()).or_insert_with(|| group.to_string());
            }
        }
    }
    Some(out)
}

/// The groups a master's pairs are read with when an instance is interpolated: its own of a
/// master read from a UFO ([`crate::kern_groups::current`]), the glyphs' for the others.
fn groups_of(font: &Font, master: Option<&Master>) -> KernGroups {
    if let Some(own) = master.and_then(|m| crate::kern_groups::current(font, m)) {
        return own;
    }
    let mut out = KernGroups::default();
    for g in font.glyphs.iter() {
        if let Some(r) = &g.kern_groups.right {
            out.first.insert(g.name.clone(), r.clone());
        }
        if let Some(l) = &g.kern_groups.left {
            out.second.insert(g.name.clone(), l.clone());
        }
    }
    out
}

/// Kerning interpolated over the weighted masters, stored for `target`.
///
/// A pair one master lacks takes the value its groups give it there, as in fontMath's kerning
/// math: the pair itself, then the second side's group, the first side's group, and both groups;
/// otherwise zero. The order is the compiled kern lookup's (`compile.kernValueLookup`); fontMath
/// tries the first side's group before the second. A kerning context a master lacks has the value
/// of the longest context of its pair there that its letters contain, else that of the pair, as that is what the master kerns; one in a form [`KernPattern`] does not
/// parse counts as zero. A master whose metrics are linked counts with the pairs, groups and contexts of the
/// master it follows ([`metrics_source`]), as in a compiled master and a variable font; its weight
/// stays its own. With `round`, the values are rounded half up.
fn interpolate_kerning(font: &Font, weights: &[(String, f64)], target: &str, round: bool) -> Result<Kerning, InterpError> {
    let stored = |v: f64| if round { ot_round(v) } else { v };
    let source = |id: &str| metrics_source(font, id).map_or_else(|| id.to_string(), |m| m.id.clone());
    let sources: Vec<(String, f64)> = weights.iter().map(|(id, w)| (source(id), *w)).collect();
    let weighted_masters: Vec<(&str, f64)> = sources.iter().filter(|(_, w)| *w != 0.0).map(|(id, w)| (id.as_str(), *w)).collect();
    let table = |t: &KernTable, direction: PairDirection| -> Result<KernTable, InterpError> {
        if t.0.is_empty() {
            return Ok(KernTable::default());
        }
        let instance_groups = side_groups(font, None, direction);
        // Per master: (first, second) in the reference's spelling → value.
        let mut values: Vec<(PairValues, Groups, f64)> = Vec::new();
        let mut keys: Vec<(String, String)> = Vec::new();
        let mut seen: HashSet<(String, String)> = HashSet::new();
        for &(id, w) in &weighted_masters {
            let mut map = HashMap::new();
            if let Some(mk) = t.0.iter().find(|m| m.master == id) {
                for f in &mk.firsts {
                    for (second, v) in &f.seconds {
                        let key = (f.first.clone(), second.clone());
                        if seen.insert(key.clone()) {
                            keys.push(key);
                            if keys.len() > MAX_KERN_PAIRS {
                                return Err(InterpError::LimitExceeded { what: "kerning pairs", limit: MAX_KERN_PAIRS });
                            }
                        }
                        map.insert((glyphcraft_model::glyphs_side(&f.first).into_owned(), glyphcraft_model::glyphs_side(second).into_owned()), *v);
                    }
                }
            }
            let groups = side_groups(font, font.masters.iter().find(|m| m.id == id), direction);
            values.push((map, groups, w));
        }
        let mut firsts: Vec<KernFirst> = Vec::new();
        let mut index: HashMap<String, usize> = HashMap::new();
        for (first, second) in keys {
            let (a, b) = (glyphcraft_model::glyphs_side(&first).into_owned(), glyphcraft_model::glyphs_side(&second).into_owned());
            let mut sum = 0.0;
            for (map, groups, w) in &values {
                let ga = (glyphcraft_model::side_group(&a).is_none()).then(|| groups.first.get(&a).cloned()).flatten();
                let gb = (glyphcraft_model::side_group(&b).is_none()).then(|| groups.second.get(&b).cloned()).flatten();
                let mut candidates = vec![(a.clone(), b.clone())];
                if let Some(gb) = &gb {
                    candidates.push((a.clone(), gb.clone()));
                }
                if let Some(ga) = &ga {
                    candidates.push((ga.clone(), b.clone()));
                    if let Some(gb) = &gb {
                        candidates.push((ga.clone(), gb.clone()));
                    }
                }
                let v = candidates.iter().find_map(|k| map.get(k)).copied().unwrap_or(0.0);
                sum += w * v;
            }
            if !sum.is_finite() || sum.abs() > MAX_COORDINATE {
                return Err(InterpError::BadNumber { what: format!("the kerning of {first} {second}") });
            }
            // As fontMath's kerning cleanup: a pair that comes out zero is dropped unless one side
            // is a glyph that belongs to a group (an exception).
            let exception = (glyphcraft_model::side_group(&a).is_none() && instance_groups.first.contains_key(&a))
                || (glyphcraft_model::side_group(&b).is_none() && instance_groups.second.contains_key(&b));
            if sum == 0.0 && !exception {
                continue;
            }
            let sum = stored(sum);
            let i = *index.entry(first.clone()).or_insert_with(|| {
                firsts.push(KernFirst { first: first.clone(), seconds: Vec::new() });
                firsts.len() - 1
            });
            if let Some(f) = firsts.get_mut(i) {
                f.seconds.push((second, sum));
            }
        }
        Ok(if firsts.is_empty() { KernTable::default() } else { KernTable(vec![MasterKerning { master: target.to_string(), firsts }]) })
    };
    let k = &font.kerning;
    let ordinary = ordinary_beside_contexts(font, &weighted_masters);
    // The contexts of each pair, those with the most letters first.
    let mut of_pair: HashMap<(String, String), Vec<(KernPattern<'_>, &KernContext)>> = HashMap::new();
    for c in &k.context {
        let Some(pattern) = KernPattern::parse(&c.context) else { continue };
        let list = of_pair.entry(context_pair(&pattern)).or_default();
        if list.len() < MAX_CONTEXTS_OF_PAIR {
            list.push((pattern, c));
        }
    }
    for list in of_pair.values_mut() {
        list.sort_by_key(|(p, _)| std::cmp::Reverse(p.letters()));
    }
    let context = k
        .context
        .iter()
        .filter_map(|c| {
            // A context no weighted master kerns is not in the instance.
            weighted_masters.iter().find_map(|(id, _)| c.value(id))?;
            let pattern = KernPattern::parse(&c.context);
            let pair = pattern.as_ref().map(context_pair);
            let shorter = |id: &str| {
                let list = of_pair.get(pair.as_ref()?)?;
                list.iter().filter(|(p, _)| pattern.as_ref().is_some_and(|own| own.holds_letters_of(p))).find_map(|(_, other)| other.value(id))
            };
            let pair_value = |id: &str| ordinary.get(id)?.get(pair.as_ref()?).copied();
            let v = weighted(&sources, |id| Some(c.value(id).or_else(|| shorter(id)).or_else(|| pair_value(id)).unwrap_or(0.0)))?;
            Some(KernContext { values: vec![(target.to_string(), stored(v))], ..c.clone() })
        })
        .collect();
    Ok(Kerning {
        ltr: table(&k.ltr, PairDirection::LeftToRight)?,
        rtl: table(&k.rtl, PairDirection::RightToLeft)?,
        vertical: table(&k.vertical, PairDirection::Vertical)?,
        context,
    })
}

/// Most contexts of one pair that are looked through for the value of a longer one.
const MAX_CONTEXTS_OF_PAIR: usize = 2_000;

/// The pair of a context in the reference's spelling.
fn context_pair(pattern: &KernPattern<'_>) -> (String, String) {
    (glyphcraft_model::glyphs_side(pattern.first).into_owned(), glyphcraft_model::glyphs_side(pattern.second).into_owned())
}

/// Per weighted master, the value its left-to-right pairs give the pair of each context the master lacks; a pair
/// without one is left out.
fn ordinary_beside_contexts<'m>(font: &Font, masters: &[(&'m str, f64)]) -> HashMap<&'m str, PairValues> {
    let patterns: Vec<(&KernContext, (String, String))> =
        font.kerning.context.iter().filter_map(|c| Some((c, context_pair(&KernPattern::parse(&c.context)?)))).collect();
    let mut out = HashMap::new();
    for (id, _) in masters {
        let groups = side_groups(font, font.masters.iter().find(|m| m.id == *id), PairDirection::LeftToRight);
        // The spellings that can hold the value of a pair, in lookup order.
        let mut wanted: HashMap<(String, String), Option<f64>> = HashMap::new();
        let mut spellings: Vec<(&(String, String), Vec<(String, String)>)> = Vec::new();
        for (_, pair) in patterns.iter().filter(|(c, _)| c.value(id).is_none()) {
            let (a, b) = pair;
            let group_of =
                |side: &String, of: &HashMap<String, String>| (glyphcraft_model::side_group(side).is_none()).then(|| of.get(side).cloned()).flatten();
            let (ga, gb) = (group_of(a, &groups.first), group_of(b, &groups.second));
            let list = [(Some(a), Some(b)), (Some(a), gb.as_ref()), (ga.as_ref(), Some(b)), (ga.as_ref(), gb.as_ref())];
            let list: Vec<(String, String)> = list.into_iter().filter_map(|(a, b)| Some((a?.clone(), b?.clone()))).collect();
            wanted.extend(list.iter().map(|key| (key.clone(), None)));
            spellings.push((pair, list));
        }
        if spellings.is_empty() {
            continue;
        }
        for f in font.kerning.ltr.0.iter().filter(|m| m.master == *id).flat_map(|m| &m.firsts) {
            let first = glyphcraft_model::glyphs_side(&f.first);
            for (second, v) in &f.seconds {
                if let Some(slot) = wanted.get_mut(&(first.to_string(), glyphcraft_model::glyphs_side(second).into_owned())) {
                    *slot = Some(*v);
                }
            }
        }
        let value = |list: &[(String, String)]| list.iter().find_map(|key| wanted.get(key).copied().flatten());
        out.insert(*id, spellings.iter().filter_map(|(pair, list)| Some(((*pair).clone(), value(list)?))).collect());
    }
    out
}

/// Variation models of a designspace's glyphs, cached by their sources' normalized locations, so
/// glyphs with the same sources share one model.
#[derive(Clone, Debug, Default)]
pub struct ModelCache {
    /// Keyed by the locations' bits and the extrapolation flag, so equal locations share an
    /// entry.
    models: HashMap<Vec<u64>, Arc<VariationModel>>,
}

impl ModelCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// The model of sources at `locations`, built once. Past [`MAX_CACHED_MODELS`] entries the
    /// cache is emptied first.
    pub fn get(&mut self, locations: &[NormLocation], extrapolate: bool) -> Result<Arc<VariationModel>, InterpError> {
        let mut key: Vec<u64> = Vec::with_capacity(locations.iter().map(|l| l.0.len() + 1).sum::<usize>() + 1);
        key.push(u64::from(extrapolate));
        for l in locations {
            key.push(l.0.len() as u64);
            // −0 and 0 are the same location.
            key.extend(l.0.iter().map(|v| if *v == 0.0 { 0 } else { v.to_bits() }));
        }
        if let Some(m) = self.models.get(&key) {
            return Ok(Arc::clone(m));
        }
        let raw: Vec<Vec<f64>> = locations.iter().map(|l| l.0.clone()).collect();
        let model = Arc::new(VariationModel::new(&raw, extrapolate)?);
        if self.models.len() >= MAX_CACHED_MODELS {
            self.models.clear();
        }
        self.models.insert(key, Arc::clone(&model));
        Ok(model)
    }

    pub fn clear(&mut self) {
        self.models.clear();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use glyphcraft_model::plist::{Str, Value};
    use glyphcraft_model::{
        AxisRule, Font, Glyph, Hoi, HoiAxis, HoiCurve, Instance, KernFirst, KernTable, Layer, MasterKerning, MetricValue, Node, NodeKind, Param,
        Path, PerAxis, Rare, Shape,
    };

    use super::*;
    use crate::sources::tests::{font_with, glyph, layer, master, rect};

    /// The width of the first rectangle of `name`'s only layer in `font`.
    fn rect_width(font: &Font, name: &str) -> f64 {
        let g = font.glyph(name).unwrap();
        assert_eq!(g.layers.len(), 1, "one layer per glyph");
        let Some(Shape::Path(p)) = g.layers[0].shapes.first() else { panic!("no path") };
        p.nodes.iter().map(|n| n.x).fold(f64::MIN, f64::max)
    }

    fn rect_height(font: &Font, name: &str) -> f64 {
        let Some(Shape::Path(p)) = font.glyph(name).unwrap().layers[0].shapes.first() else { panic!("no path") };
        p.nodes.iter().map(|n| n.y).fold(f64::MIN, f64::max)
    }

    fn instance(name: &str, at: f64) -> Instance {
        Instance { name: name.into(), location: PerAxis::as_read(vec![at]), ..Instance::default() }
    }

    fn with_rules(mut l: Layer, min: Option<f64>, max: Option<f64>) -> Layer {
        l.info.attrs.axis_rules = PerAxis::as_read(vec![AxisRule { min, max }]);
        l
    }

    fn kern(master: &str, pairs: &[(&str, &str, f64)]) -> MasterKerning {
        MasterKerning {
            master: master.into(),
            firsts: pairs.iter().map(|(a, b, v)| KernFirst { first: (*a).into(), seconds: vec![((*b).into(), *v)] }).collect(),
        }
    }

    /// Thin (100) and Black (900); `n` is 100 wide in Thin and 300 in Black, its advance 500
    /// and 700; instances at `at`.
    fn two(at: &[f64], extra: Vec<Glyph>) -> Font {
        let mut black = layer("black", "black", vec![rect(300.0)]);
        black.width = 700.0;
        let mut glyphs = vec![glyph("n", vec![layer("thin", "thin", vec![rect(100.0)]), black])];
        glyphs.extend(extra);
        let mut thin = master("thin", "Thin", &[100.0]);
        thin.metric_values = glyphcraft_model::Keyed::as_read(vec![MetricValue { pos: 500.0, over: 10.0 }]);
        let mut bold = master("black", "Black", &[900.0]);
        bold.metric_values = glyphcraft_model::Keyed::as_read(vec![MetricValue { pos: 540.0, over: 20.0 }]);
        let instances = at.iter().map(|&v| instance(&format!("I{v}"), v)).collect();
        font_with(&[("Weight", "wght")], vec![thin, bold], instances, glyphs)
    }

    /// Thin Narrow (200, 60), Thin (200, 100) and Black (900, 100), where only Thin can start a
    /// variable font, in the order of `ids`, with an instance at (650, 60).
    fn minimal(ids: &[&str]) -> Font {
        let at = |id: &str| match id {
            "narrow" => ("Thin Narrow", [200.0, 60.0]),
            "thin" => ("Thin", [200.0, 100.0]),
            "black" => ("Black", [900.0, 100.0]),
            _ => ("Black Narrow", [900.0, 60.0]),
        };
        let width = |id: &str| match id {
            "narrow" => 60.0,
            "thin" => 100.0,
            "black" => 300.0,
            _ => 170.0,
        };
        let masters = ids.iter().map(|id| master(id, at(id).0, &at(id).1)).collect();
        let n = glyph("n", ids.iter().map(|id| layer(id, id, vec![rect(width(id))])).collect());
        let narrow = Instance { name: "Narrow".into(), location: PerAxis::as_read(vec![650.0, 60.0]), ..Instance::default() };
        font_with(&[("Weight", "wght"), ("Width", "wdth")], masters, vec![narrow], vec![n])
    }

    #[test]
    fn static_instances_start_from_a_master_that_spans_the_axes() {
        let options = InterpOptions::default();
        let (thin_first, notes) = instance_font_with_notes(&minimal(&["thin", "narrow", "black"]), 0, &options).unwrap();
        assert!(notes.is_empty(), "{notes:?}");
        let font = minimal(&["black", "narrow", "thin"]);
        let (black_first, notes) = instance_font_with_notes(&font, 0, &options).unwrap();
        assert_eq!(rect_width(&black_first, "n"), rect_width(&thin_first, "n"));
        assert!(notes.iter().any(|n| n.contains("origin `Black`") && n.contains("from `Thin`")), "{notes:?}");
        // What does not interpolate still comes from the declared origin.
        assert_eq!(black_first.masters[0].id, "black");
        assert_eq!(black_first.glyph("n").unwrap().layers[0].id, "black");

        let sources = GlyphSources::of(&font, &Designspace::new(&font).unwrap(), "n").unwrap();
        let single = interpolate_layer(&font, &sources, &Location(vec![650.0, 60.0]), &options).unwrap();
        assert_eq!(single.id, "black");
        let Some(Shape::Path(path)) = single.shapes.first() else { panic!("no path") };
        let right = path.nodes.iter().map(|n| n.x).fold(f64::MIN, f64::max);
        // Thin, 450 of 700 towards Black in weight, all the way to Thin Narrow in width.
        assert!((right - (60.0 + 200.0 * 450.0 / 700.0)).abs() < 1.0, "{right}");
    }

    #[test]
    fn the_declared_origins_glyphs_make_an_instance_that_starts_from_another_master() {
        let options = InterpOptions::default();
        let mut font = minimal(&["black", "narrow", "thin"]);
        let drawn = |name: &str, at: &[(&str, f64)]| glyph(name, at.iter().map(|(id, w)| layer(id, id, vec![rect(*w)])).collect());
        // Black declares the origin and Thin anchors the model. Thin lacks `h`, Black lacks `s`.
        font.glyphs.push(drawn("h", &[("black", 300.0), ("narrow", 60.0)]));
        font.glyphs.push(drawn("s", &[("narrow", 60.0), ("thin", 100.0)]));
        let (out, notes) = instance_font_with_notes(&font, 0, &options).unwrap();
        assert!(out.glyph("s").is_none(), "as fontmake's instancer leaves it out");
        assert!(notes.iter().any(|n| n.contains("`s`")) && !notes.iter().any(|n| n.contains("`h`")), "{notes:?}");
        // As the model of Black and Thin Narrow has it, from Black.
        let from_black = Designspace::new(&font).unwrap();
        let sources = GlyphSources::of(&font, &from_black, "h").unwrap();
        let expected = interpolate_layer_in(&font, &from_black, &sources, &Location(vec![650.0, 60.0]), &options).unwrap();
        assert_eq!(out.glyph("h").unwrap().layers[0].shapes, expected.shapes);
        let single = interpolate_layer(&font, &sources, &Location(vec![650.0, 60.0]), &options).unwrap();
        assert_eq!((single.id.as_str(), &single.shapes), ("black", &expected.shapes));
        // `n`, which Thin has, still starts from Thin.
        let n = rect_width(&out, "n");
        assert!((n - (60.0 + 200.0 * 450.0 / 700.0)).abs() < 1.0, "{n}");
    }

    #[test]
    fn an_origin_that_spans_the_axes_or_has_no_replacement_stays() {
        let options = InterpOptions::default();
        // With the fourth corner Black, first in the list, has a neighbour on both axes.
        let grid = minimal(&["black", "narrow", "thin", "blacknarrow"]);
        let (_, declared) = Designspace::for_static(&grid, &[650.0, 60.0]).unwrap();
        assert_eq!(declared, None);
        // Two masters apart on both axes: neither can start a variable font.
        let diagonal = minimal(&["black", "narrow"]);
        let (ds, declared) = Designspace::for_static(&diagonal, &[650.0, 60.0]).unwrap();
        assert_eq!((ds.origin().unwrap().id.as_str(), declared), ("black", None));
        let (_, notes) = instance_font_with_notes(&diagonal, 0, &options).unwrap();
        assert!(!notes.iter().any(|n| n.contains("is interpolated from")), "{notes:?}");
    }

    #[test]
    fn of_two_anchors_of_one_name_an_instance_has_the_last_ones_place_alone() {
        let mut font = two(&[400.0, 700.0], Vec::new());
        {
            let mut n = font.glyph_mut("n").unwrap();
            let placed = |list: &[(&str, f64, f64)]| list.iter().map(|(name, x, y)| Anchor::new(*name, *x, *y)).collect();
            n.layers[0].anchors = placed(&[("top", 10.0, 0.0), ("bottom", 50.0, 0.0), ("top", 100.0, 700.0)]);
            n.layers[1].anchors = placed(&[("top", 900.0, 0.0), ("top", 300.0, 860.0), ("bottom", 90.0, 0.0)]);
        }
        // The heaviest source is Thin in the first instance and Black in the second.
        for (at, want) in [(0, [("bottom", 65.0, 0.0), ("top", 175.0, 760.0)]), (1, [("bottom", 80.0, 0.0), ("top", 250.0, 820.0)])] {
            let (out, notes) = instance_font_with_notes(&font, at, &InterpOptions::default()).unwrap();
            let mut got: Vec<_> = out.glyph("n").unwrap().layers[0].anchors.iter().map(|a| (a.name.as_str(), a.x, a.y)).collect();
            got.sort_by(|a, b| a.0.cmp(b.0));
            assert_eq!(got, want, "instance {at}");
            assert!(notes.iter().any(|n| n.contains("two anchors of one name") && n.contains("`n`")), "{notes:?}");
        }
    }

    /// A mapping that goes on past the masters, on one side or on both, changes no instance: a stem goes on at the pace it has
    /// between the masters, on either side of the origin and with an intermediate layer too.
    #[test]
    fn an_axis_mapping_past_the_masters_leaves_the_pace_as_it_is() {
        let build = |ends: &[(f64, f64)], origin: &str, brace: bool, at: f64| {
            let mut n = glyph("n", vec![layer("thin", "thin", vec![rect(100.0)]), layer("black", "black", vec![rect(300.0)])]);
            if brace {
                let mut middle = layer("thin", "middle", vec![rect(250.0)]);
                middle.info.attrs.coordinates = PerAxis::as_read(vec![Some(500.0)]);
                n.layers.push(middle);
            }
            let masters = vec![master("thin", "Thin", &[200.0]), master("black", "Black", &[700.0])];
            let mut font = font_with(&[("Weight", "wght")], masters, vec![instance("I", at)], vec![n]);
            let info = Arc::make_mut(&mut font.info);
            info.params.set(glyphcraft_model::axes::ORIGIN, Value::String(Str::new(origin)));
            if !ends.is_empty() {
                info.params = crate::params::set_axis_mappings(&info.params, "wght", ends).unwrap();
            }
            rect_width(&instance_font(&font, 0, &InterpOptions::default()).unwrap(), "n")
        };
        let maps: [&[(f64, f64)]; 4] = [
            &[],
            &[(100.0, 150.0), (200.0, 200.0), (700.0, 700.0)],
            &[(200.0, 200.0), (700.0, 700.0), (900.0, 760.0)],
            &[(1.0, 150.0), (200.0, 200.0), (700.0, 700.0), (900.0, 1400.0)],
        ];
        for origin in ["thin", "black"] {
            for map in maps {
                for (at, plain, with_brace) in [(150.0, 80.0, 75.0), (300.0, 140.0, 150.0), (750.0, 320.0, 312.5)] {
                    let near = |brace: bool, wanted: f64| {
                        let got = build(map, origin, brace, at);
                        assert!((got - wanted).abs() < 1e-6, "origin {origin}, {map:?}, at {at}, brace {brace}: {got}, not {wanted}");
                    };
                    near(false, plain);
                    near(true, with_brace);
                }
            }
        }
    }

    /// A master on the other side of the origin counts for the glyphs that are drawn in it, and for no other.
    #[test]
    fn a_glyph_not_drawn_in_the_only_master_of_a_side_keeps_the_pace_of_the_others() {
        let build = |lightest: Vec<Shape>| {
            let drawn = vec![layer("thin", "thin", vec![rect(100.0)]), layer("black", "black", vec![rect(300.0)]), layer("hair", "hair", lightest)];
            let masters = vec![master("thin", "Thin", &[200.0]), master("black", "Black", &[700.0]), master("hair", "Hair", &[100.0])];
            let font = font_with(&[("Weight", "wght")], masters, vec![instance("I", 150.0)], vec![glyph("n", drawn)]);
            rect_width(&instance_font(&font, 0, &InterpOptions::default()).unwrap(), "n")
        };
        assert!((build(Vec::new()) - 80.0).abs() < 1e-6, "from Thin and Black");
        assert!((build(vec![rect(40.0)]) - 70.0).abs() < 1e-6, "between Hair and Thin");
    }

    #[test]
    fn instances_between_and_beyond_two_masters() {
        let mut font = two(&[400.0, 1000.0], Vec::new());
        Arc::make_mut(&mut font.kerning).ltr = KernTable::new(vec![kern("thin", &[("n", "n", -100.0)]), kern("black", &[("n", "n", -200.0)])]);
        let context = KernContext { context: "n n n".into(), values: vec![("thin".into(), -100.0), ("black".into(), -200.0)] };
        Arc::make_mut(&mut font.kerning).context.push(context);
        let (regular, notes) = instance_font_with_notes(&font, 0, &InterpOptions::default()).unwrap();
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(regular.masters.len(), 1);
        assert_eq!(regular.masters[0].location, PerAxis::as_read(vec![400.0]), "the master sits at the instance");
        assert_eq!(regular.masters[0].metric_values.on(regular.metrics[0].id), Some(&MetricValue { pos: 515.0, over: 13.75 }));
        assert_eq!(rect_width(&regular, "n"), 175.0);
        assert_eq!(regular.glyph("n").unwrap().layers[0].width, 575.0);
        assert_eq!(regular.glyph("n").unwrap().layers[0].id, "thin", "the origin master's layer");
        assert_eq!(regular.kerning.ltr.get("thin", "n", "n"), Some(-137.0), "rounded half up");
        assert_eq!(regular.kerning.context[0].values, [("thin".to_string(), -137.0)]);
        let exact = instance_font(&font, 0, &InterpOptions { round_kerning: false, ..InterpOptions::default() }).unwrap();
        assert_eq!(exact.kerning.ltr.get("thin", "n", "n"), Some(-137.5));
        assert_eq!(exact.kerning.context[0].values, [("thin".to_string(), -137.5)]);
        assert!(regular.resolve(&glyphcraft_model::Target::Instance(0)).is_ok(), "the instance resolves at its master");

        let (black, notes) = instance_font_with_notes(&font, 1, &InterpOptions::default()).unwrap();
        assert_eq!(rect_width(&black, "n"), 325.0, "extrapolated");
        assert!(notes.iter().any(|n| n.contains("`I1000`") && n.contains("extrapolated")), "{notes:?}");
        let refused = instance_font(&font, 1, &InterpOptions { extrapolate: false, ..InterpOptions::default() });
        assert!(matches!(refused, Err(InterpError::OutsideDesignspace { .. })), "{refused:?}");
    }

    #[test]
    fn ignore_out_of_bounds_instances_leaves_out_only_those_beyond_the_masters() {
        let mut font = two(&[400.0, 1000.0], Vec::new());
        assert_eq!(without_out_of_bounds(&font, vec![0, 1]), (vec![0, 1], Vec::new()), "the parameter is off");
        Arc::make_mut(&mut font.info).params.set(crate::params::IGNORE_OUT_OF_BOUNDS, Value::Bool(true));
        let (kept, warnings) = without_out_of_bounds(&font, vec![0, 1]);
        assert_eq!(kept, vec![0]);
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].contains("`I1000`") && warnings[0].contains("wght"), "{warnings:?}");
    }

    #[test]
    fn a_vertical_advance_a_master_leaves_at_its_default_still_interpolates() {
        // The UFO reader drops a height equal to the default, so Thin states none.
        let mut black = layer("black", "black", vec![rect(300.0)]);
        black.info.vert_width = Some(1100.0);
        black.info.vert_origin = Some(-40.0);
        let v = glyph("v", vec![layer("thin", "thin", vec![rect(100.0)]), black]);
        let mut font = two(&[500.0], vec![v]);
        let thin = &mut Arc::make_mut(&mut font.masters)[0];
        thin.params.set("typoAscender", Value::Number(Number::int(800)));
        thin.params.set("typoDescender", Value::Number(Number::int(-200)));
        let out = instance_font(&font, 0, &InterpOptions::default()).unwrap();
        let info = &out.glyph("v").unwrap().layers[0].info;
        assert_eq!(info.vert_width, Some(1050.0), "midway between the default 1000 and 1100");
        assert_eq!(info.vert_origin, None, "the origin master's origin, not interpolated");
        assert_eq!(out.glyph("n").unwrap().layers[0].info.vert_width, None, "no layer states one: none is made up");
    }

    #[test]
    fn masters_interpolate_a_parameter_they_spell_differently() {
        let number = |v: i64| Value::Number(Number::int(v));
        let mut font = two(&[500.0], Vec::new());
        let masters = Arc::make_mut(&mut font.masters);
        masters[0].params.set("typoAscender", number(800));
        masters[1].params.set("openTypeOS2TypoAscender", number(900));
        let out = instance_font(&font, 0, &InterpOptions::default()).unwrap();
        assert_eq!(out.masters[0].params.get_spelled("typoAscender"), Some(&number(850)));

        // A designspace's masters take the font's value where they state none, in any spelling.
        let mut font = two(&[500.0], Vec::new());
        font.source.format = glyphcraft_model::SourceFormat::Designspace;
        Arc::make_mut(&mut font.info).params.set("typoAscender", number(800));
        Arc::make_mut(&mut font.masters)[1].params.set("openTypeOS2TypoAscender", number(900));
        let out = instance_font(&font, 0, &InterpOptions::default()).unwrap();
        assert_eq!(out.masters[0].params.get_spelled("typoAscender"), Some(&number(850)));
    }

    #[test]
    fn alternate_layers_switch_at_inclusive_bounds() {
        let alt = glyph(
            "a",
            vec![
                layer("thin", "thin", vec![rect(100.0)]),
                layer("black", "black", vec![rect(300.0)]),
                with_rules(layer("thin", "thin-alt", vec![rect(1100.0)]), Some(600.0), None),
                with_rules(layer("black", "black-alt", vec![rect(1300.0)]), Some(600.0), None),
            ],
        );
        let font = two(&[599.0, 600.0, 900.0], vec![alt]);
        let width = |i: usize| rect_width(&instance_font(&font, i, &InterpOptions::default()).unwrap(), "a");
        assert_eq!(width(0), 224.75, "below the bound: the master layers");
        assert_eq!(width(1), 1225.0, "on the bound: the alternates");
        assert_eq!(width(2), 1300.0, "at the Black master: its alternate");
    }

    #[test]
    fn an_intermediate_layer_adds_a_source_and_a_third_master_narrows_the_span() {
        let mut brace = layer("thin", "brace", vec![rect(600.0)]);
        brace.info.attrs.coordinates = PerAxis::as_read(vec![Some(500.0)]);
        let e = glyph("e", vec![layer("thin", "thin", vec![rect(100.0)]), layer("black", "black", vec![rect(300.0)]), brace]);
        let font = two(&[500.0, 300.0], vec![e]);
        let at = |i: usize| rect_width(&instance_font(&font, i, &InterpOptions::default()).unwrap(), "e");
        assert_eq!(at(0), 600.0, "at the intermediate layer");
        assert_eq!(at(1), 350.0, "between the Thin master and the intermediate layer");

        let three = font_with(
            &[("Weight", "wght")],
            vec![master("thin", "Thin", &[100.0]), master("regular", "Regular", &[400.0]), master("black", "Black", &[900.0])],
            vec![instance("SemiBold", 650.0)],
            vec![glyph(
                "n",
                vec![
                    layer("thin", "thin", vec![rect(100.0)]),
                    layer("regular", "regular", vec![rect(150.0)]),
                    layer("black", "black", vec![rect(350.0)]),
                ],
            )],
        );
        assert_eq!(rect_width(&instance_font(&three, 0, &InterpOptions::default()).unwrap(), "n"), 250.0, "Regular and Black only");
    }

    #[test]
    fn a_linked_master_counts_with_the_vertical_metrics_and_contexts_it_follows() {
        let mut font = two(&[500.0], Vec::new());
        let link = Param::new(LINK_WITH_FIRST_MASTER, Value::Number(Number::int(1)));
        Arc::make_mut(&mut font.masters)[1].params.0.push(link);
        {
            let mut n = font.glyph_mut("n").unwrap();
            (n.layers[0].info.vert_width, n.layers[0].info.vert_origin) = (Some(900.0), Some(40.0));
            (n.layers[1].info.vert_width, n.layers[1].info.vert_origin) = (Some(1100.0), Some(60.0));
        }
        let context = KernContext { values: vec![("thin".into(), -30.0), ("black".into(), -90.0)], ..KernContext::default() };
        Arc::make_mut(&mut font.kerning).context.push(context);
        let vertical = |font: &Font| {
            let out = instance_font(font, 0, &InterpOptions::default()).unwrap();
            let layer = out.glyph("n").unwrap().layers[0].clone();
            (layer.width, layer.info.vert_width, out.kerning.context[0].values[0].1)
        };
        assert_eq!(vertical(&font), (500.0, Some(900.0), -30.0));
        font.glyph_mut("n").unwrap().layers[0].info.vert_width = None;
        let default = default_vertical_advance(&font, "thin");
        assert_eq!(vertical(&font).1, Some((default + 1100.0) / 2.0), "a height it does not state stays its own");
    }

    #[test]
    fn kerning_pairs_one_master_lacks_take_its_group_value() {
        let mut font = two(&[500.0], vec![glyph("o", vec![layer("thin", "thin", vec![rect(100.0)]), layer("black", "black", vec![rect(300.0)])])]);
        {
            let glyphs: Vec<Arc<Glyph>> = font
                .glyphs
                .iter()
                .map(|g| {
                    let mut g = Glyph::clone(g);
                    g.kern_groups.right = Some(g.name.clone());
                    g.kern_groups.left = Some(format!("{}_round", g.name));
                    Arc::new(g)
                })
                .collect();
            font.glyphs = glyphcraft_model::GlyphTable::from_glyphs(glyphs);
        }
        Arc::make_mut(&mut font.kerning).ltr = KernTable::new(vec![
            kern("thin", &[("@MMK_L_n", "@MMK_R_o_round", -100.0)]),
            kern("black", &[("n", "o", -300.0), ("@MMK_L_n", "@MMK_R_o_round", -200.0)]),
        ]);
        let out = instance_font(&font, 0, &InterpOptions::default()).unwrap();
        assert_eq!(out.kerning.ltr.get("thin", "n", "o"), Some(-200.0), "Thin's value comes from its groups");
        assert_eq!(out.kerning.ltr.get("thin", "@MMK_L_n", "@MMK_R_o_round"), Some(-150.0));
    }

    /// The value of the pair in the instance at 500 of a font whose glyphs `n` and `o` have `groups`, with the pairs
    /// `thin` and `black` in the table `table` picks.
    fn kerned(
        groups: fn(&mut Glyph),
        table: fn(&mut Kerning) -> &mut KernTable,
        thin: &[(&str, &str, f64)],
        black: &[(&str, &str, f64)],
    ) -> KernTable {
        let mut font = two(&[500.0], vec![glyph("o", vec![layer("thin", "thin", vec![rect(100.0)]), layer("black", "black", vec![rect(300.0)])])]);
        for name in ["n", "o"] {
            groups(&mut font.glyphs.get_mut(name).unwrap());
        }
        *table(Arc::make_mut(&mut font.kerning)) = KernTable::new(vec![kern("thin", thin), kern("black", black)]);
        let mut out = instance_font(&font, 0, &InterpOptions::default()).unwrap();
        table(Arc::make_mut(&mut out.kerning)).clone()
    }

    #[test]
    fn right_to_left_and_vertical_pairs_take_group_values_too() {
        // Right to left, the first glyph goes by its left group and the second by its right one.
        let rtl = kerned(
            |g| (g.kern_groups.left, g.kern_groups.right) = (Some(format!("{}l", g.name)), Some(format!("{}r", g.name))),
            |k| &mut k.rtl,
            &[("@MMK_R_nl", "@MMK_L_or", -100.0)],
            &[("n", "o", -300.0), ("@MMK_R_nl", "@MMK_L_or", -200.0)],
        );
        assert_eq!(rtl.get("thin", "n", "o"), Some(-200.0), "Thin's value comes from its groups");
        // The upper glyph goes by its bottom group, the lower one by its top group.
        let vertical = kerned(
            |g| (g.kern_groups.top, g.kern_groups.bottom) = (Some(format!("{}t", g.name)), Some(format!("{}b", g.name))),
            |k| &mut k.vertical,
            &[("@MMK_T_nb", "@MMK_B_ot", -100.0)],
            &[("n", "o", -300.0), ("@MMK_T_nb", "@MMK_B_ot", -200.0)],
        );
        assert_eq!(vertical.get("thin", "n", "o"), Some(-200.0));
    }

    #[test]
    fn a_kerning_context_one_master_lacks_counts_as_zero_there() {
        let mut font = two(&[500.0], Vec::new());
        let context = |name: &str, values: &[(&str, f64)]| KernContext {
            context: name.into(),
            values: values.iter().map(|(m, v)| (m.to_string(), *v)).collect(),
        };
        Arc::make_mut(&mut font.kerning).context = vec![context("black only", &[("black", -40.0)]), context("neither", &[("gone", 9.0)])];
        let out = instance_font(&font, 0, &InterpOptions::default()).unwrap();
        assert_eq!(out.kerning.context, [context("black only", &[("thin", -20.0)])]);
    }

    /// The instance at `at` of a font of the glyph `g` with three masters, Thin 100, Regular 400 and Black 900.
    fn three(at: f64, g: Glyph) -> Result<Font, InterpError> {
        let masters = vec![master("thin", "Thin", &[100.0]), master("regular", "Regular", &[400.0]), master("black", "Black", &[900.0])];
        instance_font(&font_with(&[("Weight", "wght")], masters, vec![instance("I", at)], vec![g]), 0, &InterpOptions::default())
    }

    #[test]
    fn only_the_masters_an_instance_uses_have_to_be_compatible() {
        let odd = || {
            let black = layer("black", "black", vec![rect(300.0), rect(10.0)]);
            glyph("n", vec![layer("thin", "thin", vec![rect(100.0)]), layer("regular", "regular", vec![rect(200.0)]), black])
        };
        assert_eq!(rect_width(&three(250.0, odd()).unwrap(), "n"), 150.0, "between Thin and Regular");
        assert!(matches!(three(650.0, odd()), Err(InterpError::Incompatible { .. })), "between Regular and Black");
    }

    #[test]
    fn paths_whose_segments_differ_do_not_interpolate() {
        let four = |kinds: [NodeKind; 4]| {
            let at = [(0.0, 0.0), (100.0, 0.0), (100.0, 700.0), (0.0, 700.0)];
            Shape::Path(Path::new(true, at.iter().zip(kinds).map(|(&(x, y), kind)| Node::new(x, y, kind)).collect()))
        };
        let of = |black: [NodeKind; 4]| {
            let g = glyph("g", vec![layer("thin", "thin", vec![rect(100.0)]), layer("black", "black", vec![four(black)])]);
            instance_font(&two(&[500.0], vec![g]), 0, &InterpOptions::default())
        };
        use NodeKind::{Curve, Line, OffCurve};
        assert!(matches!(of([Line, OffCurve, OffCurve, Curve]), Err(InterpError::Incompatible { .. })), "a curve against lines");
        assert!(of([Line, Curve, Line, Line]).is_ok(), "a curve node without handles ends a line");
    }

    #[test]
    fn an_alternate_shape_interpolates_from_its_own_layers_only() {
        // The normal shape has an intermediate layer at 700, inside the alternate range; the alternate shape, of two
        // paths, has one of its own at 800.
        let mut brace = layer("thin", "brace", vec![rect(5.0)]);
        brace.info.attrs.coordinates = PerAxis::as_read(vec![Some(700.0)]);
        let pair = |w: f64| vec![rect(w), rect(10.0)];
        let mut both = with_rules(layer("thin", "both", pair(2000.0)), Some(600.0), None);
        both.info.attrs.coordinates = PerAxis::as_read(vec![Some(800.0)]);
        let g = glyph(
            "a",
            vec![
                layer("thin", "thin", vec![rect(100.0)]),
                layer("black", "black", vec![rect(300.0)]),
                brace,
                with_rules(layer("thin", "thin-alt", pair(1100.0)), Some(600.0), None),
                with_rules(layer("black", "black-alt", pair(1300.0)), Some(600.0), None),
                both,
            ],
        );
        let font = two(&[700.0, 800.0, 500.0], vec![g]);
        let width = |i: usize| rect_width(&instance_font(&font, i, &InterpOptions::default()).unwrap(), "a");
        assert!((width(0) - (1100.0 + 900.0 * 6.0 / 7.0)).abs() < 1e-9, "between Thin's alternate and the one at 800: {}", width(0));
        assert_eq!(width(1), 2000.0, "on the alternate shape's intermediate layer");
        assert!((width(2) - (100.0 - 95.0 * 4.0 / 6.0)).abs() < 1e-9, "outside the range, the normal shape's: {}", width(2));
    }

    #[test]
    fn a_glyph_that_does_not_export_never_fails_the_instance() {
        let mut brace = layer("thin", "brace", vec![rect(5.0)]);
        brace.info.attrs.coordinates = PerAxis::as_read(vec![Some(900.0)]);
        let mut part = glyph("_part", vec![layer("thin", "thin", vec![rect(100.0)]), layer("black", "black", vec![rect(300.0)]), brace]);
        part.export = false;
        let (out, notes) = instance_font_with_notes(&two(&[500.0], vec![part.clone()]), 0, &InterpOptions::default()).unwrap();
        assert_eq!(rect_width(&out, "_part"), 100.0, "the origin master's layer");
        assert!(notes.iter().any(|n| n.contains("`_part`")), "{notes:?}");
        part.export = true;
        assert!(instance_font(&two(&[500.0], vec![part]), 0, &InterpOptions::default()).is_err(), "two layers at one location");
    }

    #[test]
    fn manual_factors_of_masters_a_glyph_lacks_go_to_the_others() {
        let sparse = glyph("sparse", vec![layer("thin", "thin", vec![rect(100.0)])]);
        let mut empty = glyph("empty", vec![layer("thin", "thin", vec![rect(100.0)]), layer("black", "black", Vec::new())]);
        empty.layers[1].width = 0.0;
        let mut font = two(&[100.0, 100.0], vec![sparse, empty]);
        for (i, factors) in [[0.25, 0.75], [0.0, 1.0]].into_iter().enumerate() {
            let manual = &mut Arc::make_mut(&mut font.instances)[i];
            manual.manual_interpolation = true;
            manual.interpolation = vec![("thin".into(), factors[0]), ("black".into(), factors[1])];
        }
        for i in 0..2 {
            let out = instance_font(&font, i, &InterpOptions::default()).unwrap();
            assert_eq!((rect_width(&out, "sparse"), rect_width(&out, "empty")), (100.0, 100.0), "instance {i}: full size");
        }
        assert_eq!(rect_width(&instance_font(&font, 0, &InterpOptions::default()).unwrap(), "n"), 250.0);
    }

    #[test]
    fn a_smart_value_one_master_leaves_unset_counts_as_the_default_ends() {
        use glyphcraft_model::{Component, PartProperty, SmartPole, SmartValue};
        let pole = |id: &str, master: &str, top: bool| {
            let mut l = layer(master, id, vec![rect(100.0)]);
            l.info.attrs.smart_poles = vec![SmartPole { property: "Width".into(), top }];
            l
        };
        let mut bar =
            glyph("_smart.bar", vec![pole("thin", "thin", false), pole("t", "thin", true), pole("black", "black", false), pole("b", "black", true)]);
        bar.info.parts = vec![PartProperty {
            name: "Width".into(),
            bottom_value: 20.0,
            top_value: 100.0,
            bottom_name: None,
            top_name: None,
            extra: Default::default(),
        }];
        bar.export = false;
        let mut set = Component::new("_smart.bar", 0.0, 0.0);
        set.info.smart_values = vec![SmartValue { property: "Width".into(), value: 100.0 }];
        let unset = Shape::Component(Component::new("_smart.bar", 0.0, 0.0));
        let c = glyph("c", vec![layer("thin", "thin", vec![unset]), layer("black", "black", vec![Shape::Component(set)])]);
        let out = instance_font(&two(&[500.0], vec![bar, c]), 0, &InterpOptions::default()).unwrap();
        let Shape::Component(c) = &out.glyph("c").unwrap().layers[0].shapes[0] else { panic!("no component") };
        assert_eq!(c.info.smart_values, [SmartValue { property: "Width".into(), value: 60.0 }]);
    }

    #[test]
    fn lists_of_whole_numbers_stay_whole() {
        // 0.96 · 1252 + 0.04 · 1252 is not 1252 in floating point, and no code page.
        let mut font = two(&[132.0], Vec::new());
        for m in Arc::make_mut(&mut font.masters) {
            m.params.set("codePageRanges", Value::Array(Array { items: vec![Value::Number(Number::int(1252))], ..Default::default() }));
        }
        let out = instance_font(&font, 0, &InterpOptions::default()).unwrap();
        let list = out.masters[0].params.get("codePageRanges").and_then(Value::as_array).unwrap();
        assert_eq!(list.items[0].as_num(), Some(glyphcraft_model::plist::Num::Int(1252)));
    }

    #[test]
    fn manual_factors_weight_y_and_local_interpolation() {
        let mut font = two(&[100.0], Vec::new());
        let mut manual = instance("Manual", 100.0);
        manual.manual_interpolation = true;
        manual.interpolation = vec![("thin".into(), 0.25), ("black".into(), 0.75)];
        Arc::make_mut(&mut font.instances).push(manual);
        assert_eq!(rect_width(&instance_font(&font, 1, &InterpOptions::default()).unwrap(), "n"), 250.0, "the stored factors, not the location");

        // Black's rectangle is taller: InterpolationWeightY moves only y coordinates.
        let mut tall = layer("black", "black", vec![Shape::Path(glyphcraft_model::Path::rect(0.0, 0.0, 300.0, 900.0))]);
        tall.width = 700.0;
        let mut font = two(&[100.0], vec![]);
        let mut glyphs: Vec<Arc<Glyph>> = font.glyphs.iter().cloned().collect();
        glyphs[0] = Arc::new(glyph("n", vec![layer("thin", "thin", vec![rect(100.0)]), tall]));
        glyphs.push(Arc::new(glyph("o", vec![layer("thin", "thin", vec![rect(100.0)]), layer("black", "black", vec![rect(300.0)])])));
        font.glyphs = glyphcraft_model::GlyphTable::from_glyphs(glyphs);
        let inst = &mut Arc::make_mut(&mut font.instances)[0];
        inst.params.0.push(Param { name: WEIGHT_Y.into(), value: Value::Number(Number::int(900)), disabled: false, extra: Default::default() });
        inst.params.0.push(Param {
            name: LOCAL_INTERPOLATION.into(),
            value: Value::String(Str::new("900; include: o")),
            disabled: false,
            extra: Default::default(),
        });
        let options = options_for(&font, 0).unwrap();
        assert_eq!(options.weight_y, Some(900.0));
        let out = instance_font(&font, 0, &options).unwrap();
        assert_eq!((rect_width(&out, "n"), rect_height(&out, "n")), (100.0, 900.0), "x at Thin, y at Black");
        assert_eq!(rect_width(&out, "o"), 300.0, "o is drawn at 900");
    }

    #[test]
    fn a_glyph_without_an_origin_layer_is_left_out_and_an_incompatible_one_is_refused() {
        let sparse = glyph("bonus", vec![layer("black", "black", vec![rect(300.0)])]);
        let (out, notes) = instance_font_with_notes(&two(&[500.0], vec![sparse]), 0, &InterpOptions::default()).unwrap();
        assert!(out.glyph("bonus").is_none());
        assert!(notes.iter().any(|n| n.contains("`bonus`")), "{notes:?}");

        let odd = glyph("odd", vec![layer("thin", "thin", vec![rect(100.0)]), layer("black", "black", vec![rect(300.0), rect(10.0)])]);
        let refused = instance_font(&two(&[500.0], vec![odd]), 0, &InterpOptions::default());
        assert!(matches!(&refused, Err(InterpError::Incompatible { glyph, .. }) if glyph == "odd"), "{refused:?}");
    }

    /// A glyph that cannot interpolate gets its nearest layer and is listed with its error, whether
    /// it exports or not; only one that does not export has a note, and the rest interpolate.
    #[test]
    fn stand_ins_are_listed_and_the_other_glyphs_interpolate() {
        let odd = |name: &str| glyph(name, vec![layer("thin", "thin", vec![rect(100.0)]), layer("black", "black", vec![rect(300.0), rect(10.0)])]);
        let mut hidden = odd("hidden");
        hidden.export = false;
        let font = two(&[800.0], vec![odd("odd"), hidden]);
        let (out, notes, stand_ins) = instance_font_with_stand_ins(&font, 0, &InterpOptions::default()).unwrap();
        let names: Vec<&str> = stand_ins.iter().map(|s| s.glyph.as_str()).collect();
        assert_eq!(names, ["odd", "hidden"], "{stand_ins:?}");
        for s in &stand_ins {
            assert!(matches!(&s.error, InterpError::Incompatible { glyph, .. } if *glyph == s.glyph), "{stand_ins:?}");
            assert_eq!(out.glyph(&s.glyph).unwrap().layers[0].shapes.len(), 2, "Black is the nearest");
        }
        assert!(notes.iter().any(|n| n.contains("`hidden`")) && !notes.iter().any(|n| n.contains("`odd`")), "{notes:?}");
        let width = rect_width(&out, "n");
        assert!(width > 100.0 && width < 300.0, "n is interpolated: {width}");
    }

    /// A 700-high rectangle `right` wide whose bottom right node has `curve` on the weight axis.
    fn curved(right: f64, curve: Option<HoiCurve>) -> Shape {
        let mut nodes = vec![
            Node::new(0.0, 0.0, NodeKind::Line),
            Node::new(right, 0.0, NodeKind::Line),
            Node::new(right, 700.0, NodeKind::Line),
            Node::new(0.0, 700.0, NodeKind::Line),
        ];
        if let Some(curve) = curve {
            let mut info = (*nodes[1].info).clone();
            info.hoi = Hoi(vec![HoiAxis { axis: "wght".into(), curve }]);
            nodes[1].info = Rare::new(info);
        }
        Shape::Path(Path::new(true, nodes))
    }

    /// The nodes of the first path of `name` in the instance font `font`.
    fn nodes_of(font: &Font, name: &str) -> Vec<(f64, f64)> {
        let Some(Shape::Path(p)) = font.glyph(name).unwrap().layers[0].shapes.first() else { panic!("no path") };
        p.nodes.iter().map(|n| (n.x, n.y)).collect()
    }

    fn close(a: (f64, f64), b: (f64, f64)) -> bool {
        (a.0 - b.0).abs() <= 1e-9 && (a.1 - b.1).abs() <= 1e-9
    }

    #[test]
    fn a_node_with_a_curve_follows_it_in_instances() {
        let ip = HoiCurve::Point { x: 200.0, y: 100.0 };
        let o = glyph("o", vec![layer("thin", "thin", vec![curved(100.0, Some(ip))]), layer("black", "black", vec![curved(300.0, None)])]);
        let font = two(&[500.0, 300.0, 100.0], vec![o]);
        let on = InterpOptions::default();
        let off = InterpOptions { hoi: false, ..InterpOptions::default() };

        let halfway = instance_font(&font, 0, &on).unwrap();
        let nodes = nodes_of(&halfway, "o");
        assert!(close(nodes[1], (200.0, 100.0)), "through the intermediate point halfway: {nodes:?}");
        assert!(close(nodes[2], (200.0, 700.0)), "nodes without a curve move in straight lines: {nodes:?}");
        let Some(Shape::Path(p)) = halfway.glyph("o").unwrap().layers[0].shapes.first() else { panic!("no path") };
        assert!(p.nodes.iter().all(|n| n.info.hoi.is_empty()), "the instance keeps no curves");

        assert!(close(nodes_of(&instance_font(&font, 1, &on).unwrap(), "o")[1], (150.0, 75.0)), "a quarter of the way");
        assert!(close(nodes_of(&instance_font(&font, 1, &off).unwrap(), "o")[1], (150.0, 0.0)), "straight with curves off");
        assert!(close(nodes_of(&instance_font(&font, 2, &on).unwrap(), "o")[1], (100.0, 0.0)), "at the lower master");

        let designspace = Designspace::new(&font).unwrap();
        let sources = GlyphSources::of(&font, &designspace, "o").unwrap();
        let one = interpolate_layer(&font, &sources, &Location(vec![500.0]), &on).unwrap();
        let Some(Shape::Path(p)) = one.shapes.first() else { panic!("no path") };
        assert!(close((p.nodes[1].x, p.nodes[1].y), (200.0, 100.0)), "one layer interpolated the same way");

        // A glyph without curves comes out the same either way.
        for i in 0..3 {
            let (a, b) = (instance_font(&font, i, &on).unwrap(), instance_font(&font, i, &off).unwrap());
            assert_eq!(a.glyph("n").unwrap().layers, b.glyph("n").unwrap().layers, "instance {i}");
        }
    }

    #[test]
    fn a_curve_bends_only_its_own_span_on_other_axes() {
        let ip = HoiCurve::Point { x: 200.0, y: 100.0 };
        let o = glyph(
            "o",
            vec![
                layer("tn", "tn", vec![curved(100.0, Some(ip))]),
                layer("bn", "bn", vec![curved(300.0, None)]),
                layer("tw", "tw", vec![curved(100.0, None)]),
                layer("bw", "bw", vec![curved(300.0, None)]),
            ],
        );
        let masters = vec![
            master("tn", "Thin Narrow", &[100.0, 50.0]),
            master("bn", "Black Narrow", &[900.0, 50.0]),
            master("tw", "Thin Wide", &[100.0, 100.0]),
            master("bw", "Black Wide", &[900.0, 100.0]),
        ];
        let at = |wdth: f64| Instance { name: format!("W{wdth}"), location: PerAxis::as_read(vec![500.0, wdth]), ..Instance::default() };
        let font = font_with(&[("Weight", "wght"), ("Width", "wdth")], masters, vec![at(50.0), at(75.0), at(100.0)], vec![o]);
        let node = |i: usize| nodes_of(&instance_font(&font, i, &InterpOptions::default()).unwrap(), "o")[1];
        assert!(close(node(0), (200.0, 100.0)), "on the curve's span: {:?}", node(0));
        assert!(close(node(1), (200.0, 50.0)), "halfway to the straight span: {:?}", node(1));
        assert!(close(node(2), (200.0, 0.0)), "on the span without a curve: {:?}", node(2));
    }

    /// A horizontal stem hint with `place` = [pos, width].
    fn stem_hint(pos: i64, width: i64) -> glyphcraft_model::Hint {
        let mut d = glyphcraft_model::plist::Dict::new();
        d.insert("horizontal", Value::Bool(true));
        d.insert(
            "place",
            Value::Array(Array { items: vec![Value::Number(Number::int(pos)), Value::Number(Number::int(width))], ..Default::default() }),
        );
        glyphcraft_model::Hint::new(Family::Glyphs, Value::Dict(d))
    }

    fn guide(name: Option<&str>, y: f64) -> glyphcraft_model::Guide {
        glyphcraft_model::Guide { y, name: name.map(str::to_string), ..glyphcraft_model::Guide::default() }
    }

    fn circle(at: f64, width: f64) -> glyphcraft_model::Annotation {
        glyphcraft_model::Annotation {
            id: Default::default(),
            kind: "Circle".into(),
            x: at,
            y: at,
            angle: 0.0,
            text: None,
            width,
            extra: glyphcraft_model::Extra::new(),
        }
    }

    fn place(layer: &Layer, i: usize) -> Vec<f64> {
        let items = &layer.info.hints[i].value.as_dict().unwrap().get("place").unwrap().as_array().unwrap().items;
        items.iter().map(|v| v.as_num().unwrap().as_f64()).collect()
    }

    #[test]
    fn guides_hints_and_annotations_interpolate_and_keep_the_template_where_counts_differ() {
        // At 400 Thin weighs 0.625 and Black 0.375, so Thin's layer is the template.
        let mut thin = layer("thin", "thin", vec![rect(100.0)]);
        thin.info.guides = vec![guide(None, 100.0), guide(Some("xh"), 400.0)];
        thin.info.hints = vec![stem_hint(80, 20)];
        thin.info.annotations = vec![circle(100.0, 10.0)];
        let mut black = layer("black", "black", vec![rect(300.0)]);
        black.info.guides = vec![guide(None, 300.0), guide(Some("xh"), 600.0)];
        black.info.hints = vec![stem_hint(120, 40)];
        black.info.annotations = vec![circle(300.0, 30.0)];
        let g = glyph("g", vec![thin.clone(), black.clone()]);

        // `h`: Black has only the named guide and no hint.
        black.info.guides = vec![guide(Some("xh"), 600.0)];
        black.info.hints.clear();
        let h = glyph("h", vec![thin, black]);

        let out = instance_font(&two(&[400.0], vec![g, h]), 0, &InterpOptions::default()).unwrap();
        let g = &out.glyph("g").unwrap().layers[0];
        let ys: Vec<f64> = g.info.guides.iter().map(|x| x.y).collect();
        assert_eq!(ys, [175.0, 475.0]);
        assert_eq!(place(g, 0), [95.0, 28.0], "whole numbers stay whole, rounded half up");
        let a = &g.info.annotations[0];
        assert_eq!((a.x, a.y, a.width), (175.0, 175.0, 17.5));

        let h = &out.glyph("h").unwrap().layers[0];
        let ys: Vec<f64> = h.info.guides.iter().map(|x| x.y).collect();
        assert_eq!(ys, [100.0, 475.0], "the unnamed guide keeps the template's place; the named one matches by name");
        assert_eq!(place(h, 0), [80.0, 20.0], "hint counts differ: the template's hint");
    }

    #[test]
    fn guides_that_share_a_name_match_in_their_order() {
        let mut thin = layer("thin", "thin", vec![rect(100.0)]);
        thin.info.guides = vec![guide(Some("stem"), 100.0), guide(Some("stem"), 500.0), guide(Some("stem"), 700.0)];
        let mut black = layer("black", "black", vec![rect(300.0)]);
        black.info.guides = vec![guide(Some("stem"), 300.0), guide(Some("stem"), 600.0)];
        let g = glyph("g", vec![thin, black]);
        let out = instance_font(&two(&[400.0], vec![g]), 0, &InterpOptions::default()).unwrap();
        let ys: Vec<f64> = out.glyph("g").unwrap().layers[0].info.guides.iter().map(|x| x.y).collect();
        assert_eq!(ys, [175.0, 537.5, 700.0], "Black has no third one, so Thin's stays");
    }

    fn pair_zones(zones: &[(i64, i64)]) -> Value {
        let pair = |&(p, s): &(i64, i64)| {
            Value::Array(Array { items: vec![Value::Number(Number::int(p)), Value::Number(Number::int(s))], ..Default::default() })
        };
        Value::Array(Array { items: zones.iter().map(pair).collect(), ..Default::default() })
    }

    fn dict_zones(zones: &[(i64, i64)]) -> Value {
        let dict = |&(p, s): &(i64, i64)| {
            let mut d = glyphcraft_model::plist::Dict::new();
            d.insert("pos", Value::Number(Number::int(p)));
            d.insert("size", Value::Number(Number::int(s)));
            Value::Dict(d)
        };
        Value::Array(Array { items: zones.iter().map(dict).collect(), ..Default::default() })
    }

    /// The forms glyphsLib's `test_family_alignment_zones` and `_from_file` read
    /// (tests/builder/custom_params_test.py at a8ceb23, Apache-2.0).
    #[test]
    fn a_zone_is_read_in_every_form_a_file_writes_it() {
        let cases = [
            ("a text pair", "(\"{709, 15}\")", Some((709.0, 15.0))),
            ("a dictionary", "({pos = 709; size = 15;})", Some((709.0, 15.0))),
            ("numbers below zero as text", "({pos = \"-216\"; size = \"-14\";})", Some((-216.0, -14.0))),
            ("a named zone", "({name = \"Marks bottom\"; position = 893; size = \"-10\";})", Some((893.0, -10.0))),
            ("a list", "((709, \"-15\"))", Some((709.0, -15.0))),
            ("no size", "({pos = 709;})", None),
            ("no number", "({pos = top; size = 15;})", None),
        ];
        let mut wrong = Vec::new();
        for (case, text, want) in cases {
            let value = glyphcraft_model::plist::openstep::parse(text).unwrap().root;
            let got = zone_numbers(&value.as_array().unwrap().items[0]);
            if got != want {
                wrong.push(format!("{case}: {got:?}, expected {want:?}"));
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn an_instance_at_a_master_takes_that_master_s_values() {
        let text = |t: &str| Value::String(glyphcraft_model::plist::Str::new(t));
        let mut font = two(&[100.0, 500.0, 900.0], Vec::new());
        {
            let masters = Arc::make_mut(&mut font.masters);
            for (m, note, upm) in [(0, "thin", 1000), (1, "black", 2000)] {
                masters[m].params.set("Autohint Note", text(note));
                masters[m].params.set("typoAscender", Value::Number(Number::int(upm)));
            }
            masters[1].params.set("Only In Black", text("yes"));
            masters[1].zones = vec![glyphcraft_model::AlignmentZone { pos: -100.0, size: -10.0 }];
        }
        let at = |font: &Font, i: usize| {
            let (out, notes) = instance_font_with_notes(font, i, &InterpOptions::default()).unwrap();
            let m = &out.masters[0];
            assert_eq!((m.id.as_str(), out.glyph("n").unwrap().layers[0].master.as_str()), ("thin", "thin"), "the layers name it");
            assert_eq!(m.location, font.instances[i].location);
            let note = m.params.get("Autohint Note").and_then(Value::as_str).unwrap_or_default().to_string();
            let ascender = m.params.get("typoAscender").and_then(Value::as_num).map(|n| n.as_f64());
            (note, ascender, m.params.get("Only In Black").is_some(), m.zones.len(), notes.iter().any(|n| n.contains("differ in number")))
        };
        assert_eq!(at(&font, 0), ("thin".into(), Some(1000.0), false, 0, false));
        assert_eq!(at(&font, 1), ("thin".into(), Some(1500.0), false, 0, true), "between the masters the origin's");
        assert_eq!(at(&font, 2), ("black".into(), Some(2000.0), true, 1, false));

        let (lone, _) = master_at(&font, &[900.0], &InterpOptions::default()).unwrap();
        assert_eq!((lone.id.as_str(), lone.params.get("Only In Black").is_some()), ("thin", true));

        font.source.format = glyphcraft_model::SourceFormat::Designspace;
        assert_eq!(at(&font, 2).0, "thin", "an instance of a designspace takes only numbers from another source");
    }

    #[test]
    fn family_alignment_zones_interpolate_and_differing_zone_counts_are_noted() {
        let with_zones = |black: Value| {
            let mut font = two(&[500.0], Vec::new());
            let masters = Arc::make_mut(&mut font.masters);
            masters[0].params.set(FAMILY_ZONES, pair_zones(&[(0, -16), (500, 16)]));
            masters[1].params.set(FAMILY_ZONES, black);
            font
        };
        let zones_of = |font: &Font| family_zones(&font.masters[0]).unwrap();

        let (out, notes) = instance_font_with_notes(&with_zones(dict_zones(&[(0, -20), (540, 20)])), 0, &InterpOptions::default()).unwrap();
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(zones_of(&out), [(0.0, -18.0), (520.0, 18.0)], "midway, in the origin master's pair form");
        assert!(out.masters[0].params.get(FAMILY_ZONES).unwrap().as_array().unwrap().items[0].as_array().is_some());

        let (out, notes) = instance_font_with_notes(&with_zones(dict_zones(&[(0, -20)])), 0, &InterpOptions::default()).unwrap();
        assert_eq!(zones_of(&out), [(0.0, -16.0), (500.0, 16.0)], "the origin master's zones");
        assert!(notes.iter().any(|n| n.contains("Family Alignment Zones differ") && n.contains("`Black` has 1")), "{notes:?}");

        let mut font = two(&[500.0], Vec::new());
        Arc::make_mut(&mut font.masters)[0].zones = vec![glyphcraft_model::AlignmentZone { pos: -100.0, size: -10.0 }];
        let (out, notes) = instance_font_with_notes(&font, 0, &InterpOptions::default()).unwrap();
        assert_eq!(out.masters[0].zones, font.masters[0].zones);
        assert!(notes.iter().any(|n| n.contains("alignment zones differ in number") && n.contains("`Black` has 0")), "{notes:?}");
    }

    /// Each master exports the list the user set on it, or else its zones or stems; an instance gets
    /// what lies between, wherever the list was set.
    #[test]
    fn lists_of_blue_values_and_stems_the_user_set_interpolate_with_the_other_masters_zones_and_stems() {
        type Lists<'a> = [Option<&'a [i64]>; 2];
        let (blues, h, v) = ("postscriptBlueValues", "postscriptStemSnapH", "postscriptStemSnapV");
        let list =
            |values: &[i64]| Value::Array(Array { items: values.iter().map(|n| Value::Number(Number::int(*n))).collect(), ..Default::default() });
        // The list, what Thin and Black have, the instances at Thin, midway and at Black, and whether
        // the one midway is noted.
        type Case<'a> = (&'a str, Lists<'a>, [Option<&'a [i64]>; 3], bool);
        let cases: [Case<'_>; 7] = [
            (blues, [Some(&[480, 496]), None], [Some(&[480, 496]), Some(&[510, 528]), None], false),
            (blues, [None, Some(&[520, 536])], [None, Some(&[510, 523]), Some(&[520, 536])], false),
            (blues, [Some(&[480, 496]), Some(&[520, 537])], [Some(&[480, 496]), Some(&[500, 517]), Some(&[520, 537])], false),
            (v, [Some(&[30]), None], [Some(&[30]), Some(&[60]), None], false),
            (h, [None, Some(&[80, 100])], [None, None, Some(&[80, 100])], true),
            (blues, [Some(&[480, 496]), Some(&[520, 536, 700, 712])], [Some(&[480, 496]), Some(&[480, 496]), Some(&[520, 536, 700, 712])], true),
            (h, [None, None], [None, None, None], false),
        ];
        for (name, set, want, noted) in cases {
            let mut font = two(&[100.0, 500.0, 900.0], Vec::new());
            font.source.format = glyphcraft_model::SourceFormat::Designspace;
            font.stems = [true, false].map(|horizontal| glyphcraft_model::StemDef { horizontal, ..Default::default() }).to_vec().into();
            let own = [((500.0, 10.0), [40.0, 50.0]), ((540.0, 20.0), [60.0, 90.0])];
            for ((m, values), ((pos, size), stems)) in Arc::make_mut(&mut font.masters).iter_mut().zip(set).zip(own) {
                m.metric_values.values_mut().for_each(|v| v.over = 0.0);
                m.zones = vec![glyphcraft_model::AlignmentZone { pos, size }];
                m.stem_values = glyphcraft_model::Keyed::as_read(stems.to_vec());
                if let Some(values) = values {
                    let mut p = Param::new(name, list(values));
                    p.mark_hint_list();
                    m.params.0.push(p);
                }
            }
            for (i, want) in want.into_iter().enumerate() {
                let (out, notes) = instance_font_with_notes(&font, i, &InterpOptions::default()).unwrap();
                let rows: Vec<&Param> = out.masters[0].params.0.iter().filter(|p| p.name == name).collect();
                assert_eq!(rows.iter().map(|p| &p.value).collect::<Vec<_>>(), want.map(list).iter().collect::<Vec<_>>(), "{name} {set:?} #{i}");
                assert!(rows.iter().all(|p| p.is_set_by_user()), "a UFO saved from the instance has it");
                assert_eq!(notes.iter().any(|n| n.contains(name)), noted && i == 1, "{notes:?}");
            }
        }
    }
    /// Lists a UFO's reader kept as written, in masters without zones or stems, interpolate as the user's do.
    #[test]
    fn lists_kept_as_written_interpolate() {
        let name = "postscriptBlueValues";
        let list =
            |values: [i64; 2]| Value::Array(Array { items: values.iter().map(|n| Value::Number(Number::int(*n))).collect(), ..Default::default() });
        let mut font = two(&[100.0, 500.0, 900.0], Vec::new());
        font.source.format = glyphcraft_model::SourceFormat::Designspace;
        for (m, values) in Arc::make_mut(&mut font.masters).iter_mut().zip([[480, 496], [520, 540]]) {
            m.metric_values.values_mut().for_each(|v| v.over = 0.0);
            let mut p = Param::new(name, list(values));
            p.extra.push(glyphcraft_model::Family::Ufo, glyphcraft_model::AS_WRITTEN, Value::Number(Number::int(1)));
            m.params.0.push(p);
        }
        for (i, want) in [[480, 496], [500, 518], [520, 540]].into_iter().enumerate() {
            let (out, notes) = instance_font_with_notes(&font, i, &InterpOptions::default()).unwrap();
            assert_eq!(out.masters[0].params.get(name), Some(&list(want)), "#{i}");
            assert!(notes.is_empty(), "{notes:?}");
        }
        // A layer of the thin source's UFO at 500 has the list of that UFO.
        let masters = Arc::make_mut(&mut font.masters);
        let mut medium = Master { params: Params::default(), ..masters[0].clone() };
        (medium.id, medium.name, medium.location) = ("medium".into(), "Medium".into(), PerAxis::as_read(vec![500.0]));
        for m in [&mut masters[0], &mut medium] {
            m.extra.insert(glyphcraft_model::Family::Designspace, "filename", Value::String("Thin.ufo".into()));
        }
        medium.extra.insert(glyphcraft_model::Family::Designspace, "layer", Value::String("medium".into()));
        masters.push(medium);
        let layer = Layer { id: "medium".into(), master: "medium".into(), ..font.glyph("n").unwrap().layers[0].clone() };
        font.glyph_mut("n").unwrap().layers.push(layer);
        for (i, want) in [[480, 496], [480, 496], [520, 540]].into_iter().enumerate() {
            let (out, notes) = instance_font_with_notes(&font, i, &InterpOptions::default()).unwrap();
            assert_eq!(out.masters[0].params.get(name), Some(&list(want)), "#{i}");
            assert!(notes.is_empty(), "{notes:?}");
        }
    }

    #[test]
    fn stem_values_interpolate() {
        let mut font = two(&[100.0, 500.0, 700.0, 900.0], Vec::new());
        font.stems = [true, false].map(|horizontal| glyphcraft_model::StemDef { horizontal, ..Default::default() }).to_vec().into();
        for (m, stems) in Arc::make_mut(&mut font.masters).iter_mut().zip([[40.0, 50.0], [60.0, 90.0]]) {
            m.stem_values = glyphcraft_model::Keyed::as_read(stems.to_vec());
        }
        for (i, want) in [[40.0, 50.0], [50.0, 70.0], [55.0, 80.0], [60.0, 90.0]].into_iter().enumerate() {
            let out = instance_font_with_notes(&font, i, &InterpOptions::default()).unwrap().0;
            assert_eq!(*out.masters[0].stem_values.in_order(&out.stems), want, "#{i}");
        }
    }

    /// Black's lists end before Thin's. The instance sits at Black, and its own weights ask for Thin.
    #[test]
    fn an_instance_has_the_stems_and_numbers_of_the_masters_its_weights_name() {
        let mut font = two(&[900.0], Vec::new());
        font.stems = vec![glyphcraft_model::StemDef::default(); 2].into();
        font.numbers = vec![glyphcraft_model::NumberDef::default(); 2].into();
        for (m, values) in Arc::make_mut(&mut font.masters).iter_mut().zip([vec![40.0, 50.0], vec![60.0]]) {
            m.stem_values = glyphcraft_model::Keyed::as_read(values.clone());
            m.number_values = glyphcraft_model::Keyed::as_read(values);
        }
        let values = |font: &Font| {
            let out = instance_font(font, 0, &InterpOptions::default()).unwrap();
            let m = &out.masters[0];
            (m.stem_values.in_order(&out.stems).to_vec(), m.number_values.in_order(&out.numbers).to_vec())
        };
        assert_eq!(values(&font), (vec![60.0], vec![60.0]), "Black's own");
        let inst = &mut Arc::make_mut(&mut font.instances)[0];
        inst.manual_interpolation = true;
        inst.interpolation = vec![("thin".into(), 1.0)];
        assert_eq!(values(&font), (vec![40.0, 50.0], vec![40.0, 50.0]));
    }
}
