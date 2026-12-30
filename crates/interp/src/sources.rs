//! The sources a glyph interpolates from (M9.3).
//!
//! Rows: `intermediateLayer.purpose`, `intermediateLayer.inheritsEmptyCoordinates`,
//! `alternateLayer.definition`, `alternateLayer.onePerMaster`,
//! `alternateLayer.combinedWithIntermediate`, `alternateLayer.onMasterLayer`.
//!
//! Contract:
//! - The main sources are the glyph's master layers (of the designspace's masters) and its
//!   intermediate layers. An intermediate layer's location is its `coordinates`, a missing
//!   coordinate taking its master's value. Layers of masters a setting disabled are left out,
//!   as are layers outside a variable font's part of the designspace ([`crate::regions`]).
//! - Alternate layers are grouped by their distinct range sets (at most
//!   [`crate::MAX_RANGE_SETS`]). A set's sources are its alternate layers, at their masters'
//!   locations or, for a layer that is both alternate and intermediate, at its own coordinates.
//!   The reverse partners (`]…[` written as a range that excludes the interval) are separate sets.
//! - A master that has no layer in the glyph is listed in [`GlyphSources::missing_masters`];
//!   interpolation then uses a sub-model without it.
//! - A master layer may carry a range itself (`alternateLayer.onMasterLayer`). When a layer under
//!   the same master, and only one, is an alternate layer with every bound empty (the `[]` partner,
//!   [`glyphcraft_model::alternates`]), the partner is the master's main source and the master
//!   layer joins the alternate set of its range.
//!   Without a partner the master layer is both. A `[]` layer whose master layer has no range is
//!   no source at all.
//! - Range sets are told apart by the box they cover, an empty bound standing for the axis end,
//!   as both oracles group alternate layers.
//! - An alternate set that has no layer at some master's location takes that master's main
//!   source there, as both oracles do; the handbook asks for one alternate layer under every
//!   master (`alternateLayer.onePerMaster`) and does not say what happens without one.
//! - Colour, SVG, bitmap and smart-glyph pole layers are no sources; backup layers are ignored.
//! - A layer marked inactive ([`is_inactive`]) is no source: it is listed in
//!   [`GlyphSources::inactive`], and interpolation uses a sub-model without it. The mark has no
//!   effect on the main layer of a master that an interpolation starts from ([`starts`]).
//! - Two sources at one location, a location that is not finite, and more than
//!   [`crate::MAX_SOURCES`] sources are refused.

use std::collections::HashSet;
use std::sync::Arc;

use glyphcraft_model::alternates::{coverage, has_range, normal_layer, partner};
use glyphcraft_model::axes::design_spans;
use glyphcraft_model::fc_keys::SOURCE_INACTIVE;
use glyphcraft_model::plist::{Number, Value};
pub use glyphcraft_model::sources::is_inactive;
use glyphcraft_model::sources::is_start;
use glyphcraft_model::{Font, Glyph, GlyphTable, Layer};

use crate::designspace::{Designspace, Location, MasterInfo, variable_settings};
use crate::instance::InterpOptions;
use crate::labels::layer_title;
use crate::regions::{self, SettingLimits, has_discrete_axes};
use crate::rules::RangeSet;
use crate::{InterpError, MAX_AXES, MAX_COORDINATE, MAX_INSTANCES, MAX_RANGE_SETS, MAX_SOURCES};

/// One source of a glyph: a layer at a location.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    /// The layer's id.
    pub layer_id: String,
    /// The master the layer belongs to.
    pub master: String,
    /// Internal coordinates, one per designspace axis.
    pub location: Location,
    /// The layer stands at its master's location: a master layer, the `[]` partner standing in
    /// for one, or an alternate layer without coordinates of its own. `false` for an intermediate
    /// layer.
    pub is_master: bool,
}

/// The alternate layers of one range set.
#[derive(Clone, Debug, PartialEq)]
pub struct AlternateSet {
    pub ranges: RangeSet,
    /// How much of the font's designspace the ranges cover
    /// ([`glyphcraft_model::alternates::coverage`]). It counts every axis of the font, so that one
    /// set is the narrower one in every designspace made of the font.
    pub coverage: f64,
    /// The set's layers in glyph order, then the main sources taken for masters the set has no
    /// layer for, in master order.
    pub sources: Vec<Source>,
}

/// Everything one glyph interpolates from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GlyphSources {
    pub glyph: String,
    /// Master layers and intermediate layers, master layers first in master order.
    pub main: Vec<Source>,
    /// The alternate sets, in the order their first layer appears in the glyph.
    pub alternates: Vec<AlternateSet>,
    /// Ids of the designspace's masters the glyph has no layer for.
    pub missing_masters: Vec<String>,
    /// The sources an inactive mark leaves out, main and alternate ones, in glyph order.
    pub inactive: Vec<Source>,
}

/// Marks `layer` as left out of interpolation, or takes the mark off.
pub fn set_inactive(layer: &mut Layer, inactive: bool) {
    let data = &mut layer.info.user_data;
    if inactive {
        data.0.insert(SOURCE_INACTIVE, Value::Number(Number::int(1)));
    } else {
        data.0.entries.retain(|(k, _)| k.as_str() != SOURCE_INACTIVE);
    }
}

/// Whether an interpolation in `designspace` starts from the master with the id `master`: from its origin, and in the
/// designspace of a whole font with discrete axes, which is never interpolated as one, from the origin of each of their values
/// ([`glyphcraft_model::sources::start_at`]).
pub fn starts(font: &Font, designspace: &Designspace, master: &str) -> bool {
    if designspace.pinned().is_empty() && has_discrete_axes(font) {
        return designspace.master(master).is_some() && is_start(font, master);
    }
    designspace.origin().is_some_and(|o| o.id == master)
}

/// The ids of the masters that the variable font settings of `font` start from. A setting that disables masters or takes a
/// part of an axis can start from another one than the font does. One that cannot be made has none.
pub fn setting_starts(font: &Font) -> Vec<String> {
    let settings = variable_settings(font);
    if settings.is_empty() {
        return Vec::new();
    }
    let document = regions::kept_document(font);
    let limits = SettingLimits::new(font, document.as_ref());
    let start = |setting: usize| {
        let taken = limits.of(setting).ok()?;
        let designspace = Designspace::for_setting_within(font, setting, || Ok(taken)).ok()?;
        designspace.origin().map(|o| o.id.clone())
    };
    let mut out: Vec<String> = settings.into_iter().filter(|i| *i < MAX_INSTANCES).filter_map(start).collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// What a layer is to the interpolation of its glyph ([`source_use`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SourceUse {
    /// It takes part.
    pub active: bool,
    /// An interpolation starts from it ([`starts`]): it takes part whatever its mark says.
    pub origin: bool,
}

/// What `layer` is to the interpolation of `glyph`; `None` for a layer that is no source, or one of a master that a setting
/// disabled.
pub fn source_use(font: &Font, designspace: &Designspace, glyph: &Glyph, layer: &Layer) -> Option<SourceUse> {
    if !layer.is_source_layer() {
        return None;
    }
    let master = designspace.master(&layer.master)?;
    let origin = starts(font, designspace, &master.id) && normal_layer(glyph, &master.id).is_some_and(|main| main.id == layer.id);
    Some(SourceUse { active: origin || !is_inactive(layer), origin })
}

/// The ids of the layers of `glyph` that are left out of its interpolation.
pub fn left_out<'g>(font: &Font, glyph: &'g Glyph) -> Vec<&'g str> {
    if !glyph.layers.iter().any(is_inactive) {
        return Vec::new();
    }
    let Ok(space) = Designspace::new(font) else { return Vec::new() };
    let out = |layer: &&Layer| source_use(font, &space, glyph, layer).is_some_and(|used| !used.active);
    glyph.layers.iter().filter(out).map(|layer| layer.id.as_str()).collect()
}

/// The ids of the sources of `glyph` that take part in its interpolation with the layer `own`, that one too: the layer alone
/// when it is left out itself. `None` while no layer of the glyph is left out.
pub fn used_with(font: &Font, glyph: &Glyph, own: &str) -> Option<Vec<String>> {
    let out = left_out(font, glyph);
    if out.is_empty() {
        return None;
    }
    if out.contains(&own) {
        return Some(vec![own.to_string()]);
    }
    let used = |layer: &&Layer| layer.is_source_layer() && !out.contains(&layer.id.as_str());
    Some(glyph.layers.iter().filter(used).map(|layer| layer.id.clone()).collect())
}

/// Whether any layer of `font` is marked as left out of interpolation.
pub fn has_inactive(font: &Font) -> bool {
    font.glyphs.iter().any(|g| g.layers.iter().any(is_inactive))
}

/// `font` with the inactive and missing drawings a variable font needs drawn from the glyph's other sources
/// ([`crate::left_out`]); `None` when that changes nothing. A master layer inside the places those reach stays marked and shows the
/// interpolation there, for what uses the glyph at that master (a decomposed component, the mark positions). Beyond
/// them the drawings of a static style there are sources. A layer whose glyph cannot be interpolated keeps its drawing.
pub fn with_inactive_interpolated(font: &Font, designspace: &Designspace, options: &InterpOptions) -> Result<Option<Font>, InterpError> {
    with_these_interpolated(font, designspace, options, |_| true)
}

/// [`with_inactive_interpolated`] for the glyphs whose names `these` holds for; the others stay as they are.
pub fn with_these_interpolated(
    font: &Font,
    designspace: &Designspace,
    options: &InterpOptions,
    these: impl Fn(&str) -> bool,
) -> Result<Option<Font>, InterpError> {
    let sparse: Vec<bool> = designspace.masters().iter().map(|m| crate::left_out::is_sparse(font, &m.id)).collect();
    let incomplete =
        |g: &Glyph| (g.layers.iter().any(is_inactive) || designspace.masters().iter().any(|m| g.layer(&m.id).is_none())) && these(&g.name);
    if !font.glyphs.iter().any(|g| incomplete(g)) {
        return Ok(None);
    }
    let mut changed = false;
    let mut glyphs = Vec::with_capacity(font.glyphs.len());
    for g in font.glyphs.iter() {
        let sources = incomplete(g).then(|| GlyphSources::of(font, designspace, &g.name).ok()).flatten();
        let new = match &sources {
            Some(sources) => {
                let missing = crate::left_out::missing(designspace, &sparse, g, sources);
                // A master that holds few glyphs on purpose leaves nothing to draw.
                let any = !missing.is_empty() || g.layers.iter().any(is_inactive);
                if any { crate::left_out::redrawn(font, designspace, g, sources, &missing, options)? } else { None }
            }
            None => None,
        };
        changed |= new.is_some();
        glyphs.push(new.map_or_else(|| Arc::clone(g), Arc::new));
    }
    if !changed {
        return Ok(None);
    }
    let mut out = font.clone();
    out.glyphs = GlyphTable::from_glyphs(glyphs);
    Ok(Some(out))
}

impl GlyphSources {
    /// The sources of `glyph` in `designspace`.
    pub fn of(font: &Font, designspace: &Designspace, glyph: &str) -> Result<GlyphSources, InterpError> {
        GlyphSources::read(font, designspace, glyph, false)
    }

    /// The sources of `glyph` to compare its drawings with each other. Unlike [`GlyphSources::of`] it takes masters that sit
    /// at one location: that is a fault of the masters ([`crate::problems::SHARED_LOCATION`]) and says nothing about the glyph.
    pub fn to_compare(font: &Font, designspace: &Designspace, glyph: &str) -> Result<GlyphSources, InterpError> {
        GlyphSources::read(font, designspace, glyph, true)
    }

    fn read(font: &Font, designspace: &Designspace, glyph: &str, masters_may_meet: bool) -> Result<GlyphSources, InterpError> {
        let g = font.glyph(glyph).ok_or_else(|| InterpError::UnknownGlyph(glyph.to_string()))?;
        let mut out = GlyphSources { glyph: glyph.to_string(), ..GlyphSources::default() };

        for m in designspace.masters() {
            let Some(layer) = g.layer(&m.id) else {
                out.missing_masters.push(m.id.clone());
                continue;
            };
            let main = partner(g, &m.id).unwrap_or(layer);
            let source = Source { layer_id: main.id.clone(), master: m.id.clone(), location: m.location.clone(), is_master: true };
            let list = if is_inactive(main) && !starts(font, designspace, &m.id) { &mut out.inactive } else { &mut out.main };
            push_limited(list, source)?;
        }
        for layer in &g.layers {
            let a = &layer.info.attrs;
            if layer.is_master_layer() || !is_outline_layer(layer) || !a.axis_rules.is_empty() || a.coordinates.is_empty() {
                continue;
            }
            let Some(m) = designspace.master(&layer.master) else { continue };
            if !designspace.admits(|i| a.coordinates.at_place(&font.axes, i)) {
                continue;
            }
            let list = if is_inactive(layer) { &mut out.inactive } else { &mut out.main };
            push_limited(
                list,
                Source { layer_id: layer.id.clone(), master: m.id.clone(), location: own_location(font, designspace, m, layer)?, is_master: false },
            )?;
        }
        check_distinct(font, g, &out.main, masters_may_meet)?;

        let mut boxes: Vec<Vec<(u64, u64)>> = Vec::new();
        let spans = if g.layers.iter().any(has_range) { design_spans(font) } else { Vec::new() };
        for layer in &g.layers {
            if !has_range(layer) || (!layer.is_master_layer() && !is_outline_layer(layer)) {
                continue;
            }
            let Some(m) = designspace.master(&layer.master) else { continue };
            let attrs = &layer.info.attrs;
            let rules = attrs.axis_rules.in_order(&font.axes);
            if !designspace.admits_rules(&rules) || !designspace.admits(|i| attrs.coordinates.at_place(&font.axes, i)) {
                continue;
            }
            let ranges = RangeSet::from_rules(designspace, &rules)?;
            let key = range_box(designspace, &ranges);
            let covers = coverage(&rules, &spans);
            let (location, is_master) = if layer.info.attrs.coordinates.is_empty() {
                (m.location.clone(), true)
            } else {
                (own_location(font, designspace, m, layer)?, false)
            };
            let source = Source { layer_id: layer.id.clone(), master: m.id.clone(), location, is_master };
            // The main layer of a master it starts from stays a source in spite of its mark.
            if is_inactive(layer) && !out.main.iter().any(|s| s.layer_id == source.layer_id) {
                if !out.inactive.iter().any(|s| s.layer_id == source.layer_id) {
                    push_limited(&mut out.inactive, source)?;
                }
                continue;
            }
            let set = match boxes.iter().position(|b| *b == key) {
                Some(i) => out.alternates.get_mut(i),
                None => {
                    if boxes.len() >= MAX_RANGE_SETS {
                        return Err(InterpError::LimitExceeded { what: "alternate range sets in one glyph", limit: MAX_RANGE_SETS });
                    }
                    boxes.push(key);
                    out.alternates.push(AlternateSet { ranges, coverage: covers, sources: Vec::new() });
                    out.alternates.last_mut()
                }
            };
            if let Some(set) = set {
                // The layers of a set can differ on an axis the designspace holds at one value.
                set.coverage = set.coverage.min(covers);
                push_limited(&mut set.sources, source)?;
            }
        }
        for set in &mut out.alternates {
            for s in out.main.iter().filter(|s| s.is_master) {
                if !set.sources.iter().any(|x| x.location == s.location) {
                    push_limited(&mut set.sources, s.clone())?;
                }
            }
            check_distinct(font, g, &set.sources, masters_may_meet)?;
        }
        Ok(out)
    }

    /// The sources that apply at `location`: those of the alternate set that contains it, else
    /// the main ones. The two never mix: an intermediate layer of the normal shape is no source
    /// of the alternate one, and one that is alternate too is.
    ///
    /// Bounds are inclusive. When several sets contain the location, the narrowest applies
    /// ([`GlyphSources::precedence`]).
    pub fn at(&self, location: &Location) -> Vec<&Source> {
        let holding = self.alternates.iter().zip(self.precedence()).filter(|(a, _)| a.ranges.contains(location));
        let set = holding.max_by_key(|(_, precedence)| *precedence);
        set.map_or(&self.main, |(a, _)| &a.sources).iter().collect()
    }

    /// The precedence of each alternate set, parallel to `alternates`: where several sets hold,
    /// the one with the highest number applies. The set that covers less of the designspace has
    /// the higher one; of two that cover as much, the later in the glyph.
    pub fn precedence(&self) -> Vec<usize> {
        let mut widest_first: Vec<(usize, f64)> = self.alternates.iter().map(|a| a.coverage).enumerate().collect();
        // Stable, so sets that cover as much stay in glyph order.
        widest_first.sort_by(|a, b| b.1.total_cmp(&a.1));
        let mut out = vec![0; widest_first.len()];
        for (place, (set, _)) in widest_first.into_iter().enumerate() {
            if let Some(slot) = out.get_mut(set) {
                *slot = place;
            }
        }
        out
    }

    /// Whether the glyph has intermediate layers (a source that is not at a master's location).
    pub fn has_intermediates(&self) -> bool {
        self.main.iter().any(|s| !s.is_master)
    }
}

/// A layer that draws the glyph's outline, as opposed to a colour, SVG, bitmap or smart-glyph
/// pole layer.
pub(crate) fn is_outline_layer(layer: &Layer) -> bool {
    let a = &layer.info.attrs;
    a.color_palette.is_none() && !a.full_color && !a.svg && a.sbix_size.is_none() && a.smart_poles.is_empty()
}

/// An intermediate layer's location: its coordinates matched to the designspace's axes, a
/// missing one taking its master's value.
pub(crate) fn own_location(font: &Font, designspace: &Designspace, master: &MasterInfo, layer: &Layer) -> Result<Location, InterpError> {
    let coords = &layer.info.attrs.coordinates;
    if coords.len() > MAX_AXES {
        return Err(InterpError::LimitExceeded { what: "coordinates on one layer", limit: MAX_AXES });
    }
    let mut out = Vec::with_capacity(designspace.axes().len());
    for (i, axis) in designspace.axes().iter().enumerate() {
        let inherited = master.location.0.get(i).copied().unwrap_or(axis.internal.default);
        let v = coords.at_place(&font.axes, axis.font_axis).unwrap_or(inherited);
        if !v.is_finite() || v.abs() > MAX_COORDINATE {
            return Err(InterpError::BadNumber { what: format!("the {} coordinate of a layer of `{}`", axis.tag, master.label) });
        }
        out.push(v);
    }
    Ok(Location(out))
}

fn push_limited(sources: &mut Vec<Source>, source: Source) -> Result<(), InterpError> {
    if sources.len() >= MAX_SOURCES {
        return Err(InterpError::LimitExceeded { what: "sources in one glyph", limit: MAX_SOURCES });
    }
    sources.push(source);
    Ok(())
}

/// The bits of a coordinate, with −0 and 0 the same.
pub(crate) fn bits(v: f64) -> u64 {
    if v == 0.0 { 0 } else { v.to_bits() }
}

/// The box a range set covers, an empty bound standing for the axis end.
pub(crate) fn range_box(designspace: &Designspace, ranges: &RangeSet) -> Vec<(u64, u64)> {
    designspace
        .axes()
        .iter()
        .zip(&ranges.axes)
        .map(|(axis, r)| {
            let (lowest, highest) = axis.internal_span();
            (bits(r.min.unwrap_or(lowest)), bits(r.max.unwrap_or(highest)))
        })
        .collect()
}

/// Refuses two sources at one location; with `masters_may_meet`, two layers of different masters are let through.
fn check_distinct(font: &Font, glyph: &Glyph, sources: &[Source], masters_may_meet: bool) -> Result<(), InterpError> {
    let mut seen: HashSet<Vec<u64>> = HashSet::with_capacity(sources.len());
    for (i, s) in sources.iter().enumerate() {
        if !seen.insert(s.location.0.iter().map(|&v| bits(v)).collect()) {
            let meets = |o: &&Source| o.location == s.location && !(o.is_master && s.is_master && o.master != s.master);
            if masters_may_meet && !sources.iter().take(i).any(|o| meets(&o)) {
                continue;
            }
            let title = |id: &str| glyph.layers.iter().find(|l| l.id == id).map_or_else(|| id.to_string(), |l| layer_title(font, l));
            let other = sources.iter().take(i).find(|o| o.location == s.location).map_or_else(|| "another layer".into(), |o| title(&o.layer_id));
            let message = format!("{other} and {} of `{}` are at the same location", title(&s.layer_id), glyph.name);
            return Err(InterpError::BadMasterSetup(message));
        }
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Arc;

    use glyphcraft_model::{Axis, AxisRule, Font, Glyph, GlyphTable, Instance, Layer, Master, Path, PerAxis, Shape};

    use super::*;
    use crate::instance::interpolate_layer;

    pub(crate) fn master(id: &str, name: &str, at: &[f64]) -> Master {
        Master { id: id.into(), name: name.into(), location: PerAxis::as_read(at.to_vec()), ..Master::default() }
    }

    fn axis(name: &str, tag: &str) -> Axis {
        Axis { name: name.into(), tag: tag.into(), ..Axis::default() }
    }

    /// Masters at `masters` (id, name, location) on the axes `axes` (name, tag), one static
    /// instance at `instance`, and `glyphs`.
    pub(crate) fn font_with(axes: &[(&str, &str)], masters: Vec<Master>, instances: Vec<Instance>, glyphs: Vec<Glyph>) -> Font {
        let mut f = Font::new("Test");
        f.axes = axes.iter().map(|(n, t)| axis(n, t)).collect();
        f.masters = Arc::new(masters);
        f.instances = Arc::new(instances);
        f.glyphs = GlyphTable::from_glyphs(glyphs.into_iter().map(Arc::new).collect());
        f
    }

    /// Thin (wght 100) and Black (900) with an instance at 400.
    pub(crate) fn two_masters(glyphs: Vec<Glyph>) -> Font {
        let regular = Instance { name: "Regular".into(), location: PerAxis::as_read(vec![400.0]), ..Instance::default() };
        font_with(&[("Weight", "wght")], vec![master("thin", "Thin", &[100.0]), master("black", "Black", &[900.0])], vec![regular], glyphs)
    }

    pub(crate) fn layer(master: &str, id: &str, shapes: Vec<Shape>) -> Layer {
        let mut l = Layer::new(master, 500.0);
        l.id = id.into();
        l.shapes = shapes;
        l
    }

    pub(crate) fn rect(w: f64) -> Shape {
        Shape::Path(Path::rect(0.0, 0.0, w, 700.0))
    }

    pub(crate) fn glyph(name: &str, layers: Vec<Layer>) -> Glyph {
        let mut g = Glyph::new(name);
        g.layers = layers;
        g
    }

    fn ranged(mut l: Layer, rules: &[(Option<f64>, Option<f64>)]) -> Layer {
        l.info.attrs.axis_rules = PerAxis::as_read(rules.iter().map(|&(min, max)| AxisRule { min, max }).collect());
        l
    }

    fn at(mut l: Layer, coordinates: &[Option<f64>]) -> Layer {
        l.info.attrs.coordinates = PerAxis::as_read(coordinates.to_vec());
        l
    }

    fn ids(sources: &[Source]) -> Vec<&str> {
        sources.iter().map(|s| s.layer_id.as_str()).collect()
    }

    fn sources(font: &Font, name: &str) -> Result<GlyphSources, InterpError> {
        GlyphSources::of(font, &Designspace::new(font).unwrap(), name)
    }

    #[test]
    fn intermediate_layer_inherits_empty_coordinates_from_its_master() {
        let e = glyph(
            "e",
            vec![
                layer("thin", "thin", vec![rect(100.0)]),
                layer("black", "black", vec![rect(300.0)]),
                layer("narrow", "narrow", vec![rect(80.0)]),
                at(layer("black", "brace", vec![rect(200.0)]), &[Some(400.0), None]),
                layer("thin", "backup", vec![rect(10.0)]),
            ],
        );
        let masters =
            vec![master("thin", "Thin", &[100.0, 100.0]), master("black", "Black", &[900.0, 100.0]), master("narrow", "Narrow", &[100.0, 50.0])];
        let font = font_with(&[("Weight", "wght"), ("Width", "wdth")], masters, Vec::new(), vec![e]);
        let s = sources(&font, "e").unwrap();
        assert_eq!(ids(&s.main), ["thin", "black", "narrow", "brace"], "masters first, the backup layer ignored");
        let brace = s.main.last().unwrap();
        assert_eq!((brace.location.clone(), brace.is_master, brace.master.as_str()), (Location(vec![400.0, 100.0]), false, "black"));
        assert!(s.has_intermediates() && s.alternates.is_empty() && s.missing_masters.is_empty());
    }

    #[test]
    fn alternate_layers_group_by_range_and_take_master_layers_where_missing() {
        let dollar = glyph(
            "dollar",
            vec![
                layer("thin", "thin", vec![rect(100.0)]),
                layer("black", "black", vec![rect(300.0)]),
                ranged(layer("thin", "alt-thin", vec![rect(110.0)]), &[(Some(600.0), None)]),
                // The axis end written out is the same range as an empty bound.
                ranged(layer("black", "alt-black", vec![rect(310.0)]), &[(Some(600.0), Some(900.0))]),
                ranged(layer("thin", "low-thin", vec![rect(90.0)]), &[(None, Some(300.0))]),
            ],
        );
        let font = two_masters(vec![dollar]);
        let s = sources(&font, "dollar").unwrap();
        assert_eq!(ids(&s.main), ["thin", "black"]);
        assert_eq!(s.alternates.len(), 2);
        let first = s.alternates.first().unwrap();
        assert_eq!(ids(&first.sources), ["alt-thin", "alt-black"]);
        assert_eq!(first.ranges.axes, [AxisRule { min: Some(600.0), max: None }], "the first layer's ranges");
        let second = s.alternates.get(1).unwrap();
        assert_eq!(ids(&second.sources), ["low-thin", "black"], "Black has no layer for this range: its master layer stands in");
        assert!(second.sources.iter().all(|x| x.is_master));
    }

    #[test]
    fn the_narrowest_of_the_sets_that_hold_applies() {
        // Thin at 100, Black at 900. The set from 600 has one bound and is the widest; the one
        // from 850 also has one bound and is narrower than 700 to 860, which has two.
        let mut layers = vec![layer("thin", "thin", vec![rect(100.0)]), layer("black", "black", vec![rect(300.0)])];
        let sets = [("mid", Some(700.0), Some(860.0)), ("wide", Some(600.0), None), ("top", Some(850.0), None)];
        for (name, min, max) in sets {
            for master in ["thin", "black"] {
                layers.push(ranged(layer(master, &format!("{name}-{master}"), vec![rect(200.0)]), &[(min, max)]));
            }
        }
        let font = two_masters(vec![glyph("g", layers)]);
        let s = sources(&font, "g").unwrap();
        assert_eq!(s.precedence(), [1, 0, 2]);
        let first = |v: f64| s.at(&Location(vec![v])).first().unwrap().layer_id.clone();
        let cases = [(500.0, "thin"), (650.0, "wide-thin"), (750.0, "mid-thin"), (855.0, "top-thin"), (900.0, "top-thin")];
        for (at, want) in cases {
            assert_eq!(first(at), want, "{at}");
        }
    }

    #[test]
    fn master_layer_with_a_range_trades_places_with_its_empty_partner() {
        let g = glyph(
            "g",
            vec![
                ranged(layer("thin", "thin", vec![rect(110.0)]), &[(Some(600.0), None)]),
                ranged(layer("thin", "partner", vec![rect(100.0)]), &[(None, None)]),
                layer("black", "black", vec![rect(300.0)]),
                ranged(layer("black", "alt-black", vec![rect(310.0)]), &[(Some(600.0), None)]),
                // A `[]` layer under a master whose layer has no range is no source.
                ranged(layer("black", "stray", vec![rect(1.0)]), &[(None, None)]),
            ],
        );
        let font = two_masters(vec![g]);
        let s = sources(&font, "g").unwrap();
        assert_eq!(ids(&s.main), ["partner", "black"]);
        assert!(s.main.iter().all(|x| x.is_master));
        assert_eq!(s.alternates.len(), 1);
        assert_eq!(ids(&s.alternates.first().unwrap().sources), ["thin", "alt-black"]);
    }

    #[test]
    fn layer_both_intermediate_and_alternate_serves_the_alternate_shape_at_its_coordinates() {
        let g = glyph(
            "g",
            vec![
                layer("thin", "thin", vec![rect(100.0)]),
                layer("black", "black", vec![rect(300.0)]),
                ranged(at(layer("thin", "both", vec![rect(210.0)]), &[Some(400.0)]), &[(Some(300.0), None)]),
            ],
        );
        let font = two_masters(vec![g]);
        let s = sources(&font, "g").unwrap();
        assert_eq!(ids(&s.main), ["thin", "black"], "not a main source");
        let set = s.alternates.first().unwrap();
        assert_eq!(ids(&set.sources), ["both", "thin", "black"]);
        let both = set.sources.first().unwrap();
        assert_eq!((both.location.clone(), both.is_master), (Location(vec![400.0]), false));
    }

    #[test]
    fn sources_refuse_two_layers_at_one_location_and_list_missing_masters() {
        let twice =
            glyph("a", vec![layer("thin", "thin", vec![]), layer("black", "black", vec![]), at(layer("thin", "brace", vec![]), &[Some(100.0)])]);
        let half = glyph("b", vec![layer("thin", "thin", vec![rect(100.0)])]);
        let nan = glyph("c", vec![layer("thin", "thin", vec![]), at(layer("thin", "brace", vec![]), &[Some(f64::NAN)])]);
        let font = two_masters(vec![twice, half, nan]);
        assert!(matches!(sources(&font, "a"), Err(InterpError::BadMasterSetup(m)) if m.starts_with("Thin and Thin {100} of `a`")));
        assert_eq!(sources(&font, "b").unwrap().missing_masters, ["black"]);
        assert!(matches!(sources(&font, "c"), Err(InterpError::BadNumber { .. })));
        assert!(matches!(sources(&font, "zz"), Err(InterpError::UnknownGlyph(_))));
    }

    /// An axis whose internal values fall as the external ones rise: an open bound still stands
    /// for the lowest or the highest internal value, and the box covers the same locations as the
    /// range.
    #[test]
    fn a_range_on_a_falling_axis_keeps_its_box() {
        let g = glyph(
            "g",
            vec![
                layer("light", "light", vec![rect(100.0)]),
                layer("bold", "bold", vec![rect(300.0)]),
                ranged(layer("light", "alt-light", vec![rect(110.0)]), &[(None, Some(60.0))]),
                ranged(layer("bold", "alt-bold", vec![rect(310.0)]), &[(Some(50.0), Some(60.0))]),
            ],
        );
        let mut font =
            font_with(&[("Weight", "wght")], vec![master("light", "Light", &[100.0]), master("bold", "Bold", &[50.0])], Vec::new(), vec![g]);
        let info = Arc::make_mut(&mut font.info);
        info.params = crate::params::set_axis_mappings(&info.params, "wght", &[(300.0, 100.0), (700.0, 50.0)]).unwrap();
        let ds = Designspace::new(&font).unwrap();
        let s = GlyphSources::of(&font, &ds, "g").unwrap();
        assert_eq!(s.alternates.len(), 1, "the axis end written out is the same range as an empty bound");
        let region = s.alternates.first().unwrap().ranges.to_box(&ds).unwrap();
        let spans: Vec<(usize, f64, f64)> = region.0.iter().map(|x| (x.axis, x.min, x.max)).collect();
        assert_eq!(spans, [(0, 0.8, 1.0)], "from internal 60 to the Bold end, not the whole axis");
    }

    #[test]
    fn inactive_sources_leave_interpolation_but_the_origin_stays() {
        let off = |mut l: Layer| {
            set_inactive(&mut l, true);
            l
        };
        let g = glyph(
            "g",
            vec![
                off(layer("thin", "thin", vec![rect(100.0)])),
                layer("black", "black", vec![rect(900.0)]),
                off(at(layer("thin", "brace", vec![rect(700.0)]), &[Some(500.0)])),
                off(ranged(layer("black", "alt", vec![rect(1.0)]), &[(Some(600.0), None)])),
            ],
        );
        let mut font = two_masters(vec![g]);
        let s = sources(&font, "g").unwrap();
        assert_eq!(ids(&s.main), ["thin", "black"], "the origin's mark has no effect");
        assert_eq!(ids(&s.inactive), ["brace", "alt"]);
        assert!(s.alternates.is_empty(), "a set without an active layer is no set");
        let width = |font: &Font| {
            let l = interpolate_layer(font, &sources(font, "g").unwrap(), &Location(vec![500.0]), &InterpOptions::default()).unwrap();
            match l.shapes.first() {
                Some(Shape::Path(p)) => p.nodes.iter().map(|n| n.x).fold(0.0, f64::max),
                _ => 0.0,
            }
        };
        assert_eq!(width(&font), 500.0, "halfway between the masters, not the intermediate layer's 700");
        let glyphs: Vec<Glyph> = font
            .glyphs
            .iter()
            .map(|g| {
                let mut g = Glyph::clone(g);
                g.layers.iter_mut().for_each(|l| set_inactive(l, false));
                g
            })
            .collect();
        font.glyphs = GlyphTable::from_glyphs(glyphs.into_iter().map(Arc::new).collect());
        assert!(!has_inactive(&font));
        assert_eq!(width(&font), 700.0);
    }

    #[test]
    fn a_font_without_inactive_layers_is_not_redrawn() {
        let font = two_masters(vec![glyph("g", vec![layer("thin", "thin", vec![rect(100.0)]), layer("black", "black", vec![rect(300.0)])])]);
        let ds = Designspace::new(&font).unwrap();
        assert!(with_inactive_interpolated(&font, &ds, &InterpOptions::default()).unwrap().is_none());
    }

    #[test]
    fn alternate_ranges_include_both_bounds() {
        let font = two_masters(Vec::new());
        let ds = Designspace::new(&font).unwrap();
        let set = RangeSet::from_rules(&ds, &[AxisRule { min: Some(600.0), max: Some(800.0) }]).unwrap();
        for (v, inside) in [(600.0, true), (700.0, true), (800.0, true), (599.9, false), (800.1, false), (f64::NAN, false)] {
            assert_eq!(set.contains(&Location(vec![v])), inside, "{v}");
        }
        let open = RangeSet::from_rules(&ds, &[AxisRule { min: Some(600.0), max: None }]).unwrap();
        assert!(open.contains(&Location(vec![10_000.0])), "an empty bound is open, also beyond the axis");
        assert!(!open.contains(&Location(vec![600.0, 1.0])), "a location of the wrong length");
        let bounded_beyond = [AxisRule::default(), AxisRule { min: Some(1.0), max: None }];
        assert!(RangeSet::from_rules(&ds, &bounded_beyond).is_err(), "a bound on an axis the font lacks");
        assert!(RangeSet::from_rules(&ds, &[AxisRule::default(), AxisRule::default()]).is_ok(), "open rules beyond the axes are harmless");
        assert!(RangeSet::from_rules(&ds, &[AxisRule { min: Some(f64::INFINITY), max: None }]).is_err());
        let reversed = RangeSet::from_rules(&ds, &[AxisRule { min: Some(800.0), max: Some(600.0) }]);
        assert_eq!(reversed, Err(InterpError::ReversedRange { axis: 1, min: 800.0, max: 600.0 }), "a range whose ends are swapped");
        assert!(RangeSet::from_rules(&ds, &vec![AxisRule::default(); MAX_AXES + 1]).is_err());
    }
}
