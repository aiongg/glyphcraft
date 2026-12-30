//! Interpolatable masters (M2.9): one font per master, with the same glyphs and the same points in
//! every glyph, and a sparse font per intermediate-layer location.
//!
//! Rows: `compile.outputFormats`, `compile.cu2quAcrossMasters`, `intermediateLayer.sparseInExport`.
//!
//! The masters are drawn by the outline stage of the variable compile ([`super::Outlines`]), which
//! converts every cubic segment in all sources of a glyph at once, so a master font holds the
//! points the variable font built from it would have. What fontmake 3.12.1 writes for
//! `ttf-interpolatable` and `otf-interpolatable` (fontmake Apache-2.0; ufo2ft's
//! `interpolatableTTFCompiler.py`, `interpolatableOTFCompiler.py` and `outlineCompiler.py`, MIT;
//! see `NOTICE`) is followed in:
//!
//! - overlaps are kept; composites stay composites in TrueType, unless a source needs the glyph
//!   drawn as contours, which then happens in every source;
//! - on-curve points that could be implied are kept, and `USE_MY_METRICS` is not set;
//! - CFF charstrings hold only `rlineto` and `rrcurveto`, without subroutines;
//! - every master has its own kerning and mark positions, and the glyphs made of alternate layers;
//! - a sparse font holds `.notdef`, without an outline and with the advance 65,535, which tells
//!   fontTools' `varLib` to leave it out of the variation, the glyphs with a layer at its
//!   location, the composites that vary there with what is drawn into them, and, as empty glyphs
//!   with that advance, the base glyphs their components need; it has only the tables of
//!   [`SPARSE_TABLES`].
//!
//! A glyph without a layer in one master, or whose layer there is left out of interpolation, is
//! drawn there as the variable font would draw it. No hints are written: TrueType instructions
//! would be compiled against each master's own points.

use std::collections::{HashMap, HashSet};

use glyphcraft_geom::{Affine, BezPath, PathEl, Point};
use glyphcraft_interp::{Designspace, GlyphSources, Location};
use glyphcraft_model::{Font, Resolved, ResolvedComponent, ResolvedGlyph, Target};
use read_fonts::{FontRef, tables::glyf::CurvePoint};
use write_fonts::FontBuilder;
use write_fonts::tables::glyf::{Contour, SimpleGlyph};
use write_fonts::types::Tag;

use super::reduce::{Reducer, places};
use super::strokes;
use super::{Outlines, Source, cff2, font_at, gvar};
use crate::components_opt::SplitGlyphs;
use crate::cubic::CubicGlyph;
use crate::outline::{self, Prepared, Settings};
use crate::source_filters::OutlineFilters;
use crate::{CompileError, Compiled, Flavour, Options, i16_of};

/// The tables a sparse font keeps (ufo2ft's `SPARSE_TTF_MASTER_TABLES` and
/// `SPARSE_OTF_MASTER_TABLES`; a CFF font's `post` holds no names and is left out).
const SPARSE_TABLES: [&[u8; 4]; 9] = [b"CFF ", b"VORG", b"glyf", b"head", b"hmtx", b"loca", b"maxp", b"post", b"vmtx"];
/// The advance that tells fontTools' `varLib` a glyph of a sparse font is no source.
const NO_SOURCE_ADVANCE: f64 = 65_535.0;

/// Which font of an interpolatable set this is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MasterSource {
    /// The master's id; for a sparse font, the master its first layer belongs to.
    pub master: String,
    /// For a sparse font, its location as an intermediate layer's name states it: `{600, 400}`.
    pub intermediate: Option<String>,
}

/// One font of an interpolatable set.
#[derive(Clone, Debug)]
pub struct MasterFont {
    pub source: MasterSource,
    pub compiled: Compiled,
}

/// `location` as the name of an intermediate layer.
fn layer_name(location: &Location) -> String {
    let values: Vec<String> = location.0.iter().map(|v| v.to_string()).collect();
    format!("{{{}}}", values.join(", "))
}

/// The designspace of `font` in the sub-space of `at`, refused when no masters can interpolate
/// in it.
fn designspace(font: &Font, at: &[f64]) -> Result<Designspace, CompileError> {
    let designspace = Designspace::for_discrete(font, at)?;
    if !designspace.axes().iter().any(|a| a.external.minimum < a.external.maximum) || designspace.masters().len() < 2 {
        return Err(CompileError::Table { table: "glyf", message: "interpolatable masters need two masters and an axis with a range".into() });
    }
    Ok(designspace)
}

/// The fonts [`compile_masters`] makes of `font`, in its order, without compiling them.
pub fn master_sources(font: &Font) -> Result<Vec<MasterSource>, CompileError> {
    let mut out = Vec::new();
    for at in glyphcraft_interp::regions::sub_space_locations(font)? {
        out.extend(master_sources_at(font, &at)?);
    }
    Ok(out)
}

fn master_sources_at(font: &Font, at: &[f64]) -> Result<Vec<MasterSource>, CompileError> {
    let designspace = designspace(font, at)?;
    let linear = glyphcraft_interp::InterpOptions { hoi: false, ..glyphcraft_interp::InterpOptions::default() };
    let drawn = glyphcraft_interp::sources::with_inactive_interpolated(font, &designspace, &linear)?;
    let font: &Font = drawn.as_ref().unwrap_or(font);
    let mut sources = Vec::new();
    // A glyph that does not export adds its places to the composites it is drawn into.
    let bases = |g: &glyphcraft_model::Glyph| -> Vec<String> {
        let shapes = g.layers.iter().filter(|l| !l.is_backup_layer()).flat_map(|l| &l.shapes);
        shapes.filter_map(|s| if let glyphcraft_model::Shape::Component(c) = s { Some(c.glyph.clone()) } else { None }).collect()
    };
    let mut used: HashSet<String> = font.glyphs.iter().filter(|g| g.export).map(|g| g.name.clone()).collect();
    let mut todo: Vec<String> = used.iter().cloned().collect();
    while let Some(name) = todo.pop() {
        for base in font.glyph(&name).map(|g| bases(g)).unwrap_or_default() {
            if used.insert(base.clone()) {
                todo.push(base);
            }
        }
    }
    for g in font.glyphs.iter().filter(|g| used.contains(&g.name)) {
        sources.push(GlyphSources::of(font, &designspace, &g.name)?);
    }
    let mut out = masters(&designspace);
    out.extend(
        places(&designspace, sources.iter())?
            .into_iter()
            .filter(|p| p.inside)
            .map(|p| MasterSource { master: p.master, intermediate: Some(layer_name(&p.location)) }),
    );
    Ok(out)
}

fn masters(designspace: &Designspace) -> Vec<MasterSource> {
    designspace.masters().iter().map(|m| MasterSource { master: m.id.clone(), intermediate: None }).collect()
}

/// Compiles every master of `font`, in the designspace's order, then every intermediate location,
/// to fonts whose outlines interpolate. Refuses incompatible glyphs and everything the static
/// compile refuses. Of `options`, the overlap removal, hinting, implied points, component metrics
/// and CFF operators and subroutines are the format's own, and a project compile and CID keying
/// do not apply.
pub fn compile_masters(font: &Font, flavour: Flavour, options: &Options) -> Result<Vec<MasterFont>, CompileError> {
    crate::parallel::with(options.threads, || master_fonts(font, flavour, options))
}

fn master_fonts(font: &Font, flavour: Flavour, options: &Options) -> Result<Vec<MasterFont>, CompileError> {
    font.check()?;
    let mut notes = Vec::new();
    let filtered = crate::source_filters::apply(font, &mut notes)?;
    let font: &Font = &filtered;
    let mut out: Vec<MasterFont> = Vec::new();
    for at in glyphcraft_interp::regions::sub_space_locations(font)? {
        out.extend(compile_masters_at(font, &at, flavour, options)?);
    }
    if let Some(first) = out.first_mut() {
        notes.append(&mut first.compiled.warnings);
        first.compiled.warnings = notes;
    }
    Ok(out)
}

fn compile_masters_at(font: &Font, at: &[f64], flavour: Flavour, options: &Options) -> Result<Vec<MasterFont>, CompileError> {
    let mut notes: Vec<String> = Vec::new();
    let designspace = designspace(font, at)?;
    notes.extend(designspace.warnings().iter().cloned().chain(designspace.origin_gap()));
    notes.extend(designspace.past_masters(font).into_iter().map(|(_, warning)| warning));
    let origin = designspace.origin().cloned().ok_or(CompileError::NotYetImplemented("a designspace without an origin"))?;
    crate::not_drawn::warn_variable(font, &designspace, options, &mut notes);
    // As in the variable compile: an inactive or missing master layer is drawn as its glyph interpolates
    // there, also where another glyph uses it as a component.
    let linear = glyphcraft_interp::InterpOptions { hoi: false, ..glyphcraft_interp::InterpOptions::default() };
    let drawn = glyphcraft_interp::sources::with_inactive_interpolated(font, &designspace, &linear)?;
    let font: &Font = drawn.as_ref().unwrap_or(font);
    let renamed = crate::export_params::renamed_masters(font, &origin.id, options, &mut notes)?;
    let font: &Font = renamed.as_ref().unwrap_or(font);
    let left_out = super::refuse_incompatible(font, &designspace, options)?;
    let mut options = master_options(options);

    let aligned = super::featvar::align_alternate_layers(font, &mut notes)?;
    let font: &Font = aligned.as_ref().unwrap_or(font);
    let with_brackets = super::featvar::with_bracket_glyphs(font, &designspace)?;
    let font: &Font = match &with_brackets {
        Some((font, made)) => {
            options.alternates.clone_from(made);
            font
        }
        None => font,
    };
    let colored = glyphcraft_color::inline::inline_left_out(font, &|name| font.glyph(name).is_some_and(|g| g.export), &mut notes);
    let font: &Font = colored.as_ref().unwrap_or(font);
    let switches = glyphcraft_color::export::read_switches(font, &Target::Master(origin.id.clone())).unwrap_or_default();
    let split = crate::color::variable::split_layer_glyphs(font, &designspace, &switches, &options, &mut notes)?;
    let prepared = crate::prepare_drawn(split.as_ref().unwrap_or(font), &mut notes);
    let prepared: &Font = &prepared;
    let mut glyph_sources: HashMap<String, GlyphSources> = HashMap::new();
    for g in prepared.glyphs.iter() {
        glyph_sources.insert(g.name.clone(), GlyphSources::of(prepared, &designspace, &g.name)?);
    }
    super::keep_uneven_corners(prepared, &origin.id, &glyph_sources, &mut options, &mut notes);
    options.components.contour_orders = crate::source_filters::contour_orders(prepared, &origin.id)?;
    // Whether a mixed glyph can be split is known once every source is drawn.
    let split_mixed = std::mem::take(&mut options.components.split_mixed) && flavour == Flavour::TrueType;

    // The sources besides the origin, masters first, as the variable compile lists them.
    let mut sources: Vec<Source> = Vec::new();
    let mut sparse: Vec<(MasterSource, Font, Resolved)> = Vec::new();
    let mut gather =
        |drawn: &Font, target: &Target, master: Option<String>, location: Location, options: &Options| -> Result<Resolved, CompileError> {
            let mut resolved = crate::drawing::resolve(drawn, target)?;
            let source_font = if master.is_some() { font } else { drawn };
            let glyphs = crate::glyph_stages(Some(source_font), &mut resolved, flavour, options, &mut Vec::new())?;
            let metrics = crate::info::derive(&resolved, &options.style_name, &mut Vec::new()).metrics;
            let normalized = designspace.to_normalized(&location)?.0;
            let index = glyphs.iter().enumerate().map(|(i, g)| (g.name.clone(), i)).collect();
            sources.push(Source { master, location, normalized, glyphs, index, metrics });
            Ok(resolved)
        };
    // At each intermediate location only the glyphs with a layer there, and what they are drawn with.
    let ordered = prepared.glyphs.iter().filter_map(|g| glyph_sources.get(&g.name));
    let mut reducer = Reducer::new(prepared);
    // The fonts the sources are drawn from: every master's first, then each location's own.
    let mut drawn_from = vec![prepared.clone()];
    let mut stroked: Vec<strokes::Drawn> =
        designspace.masters().iter().map(|m| strokes::Drawn { font: 0, master: m.id.clone(), label: m.label.clone() }).collect();
    let mut intermediates: Vec<(MasterSource, Location)> = Vec::new();
    for place in places(&designspace, ordered)? {
        crate::check_stop()?;
        if !place.inside {
            notes.push(format!("intermediate layers at {:?} lie outside the axes and were left out", place.location.0));
            continue;
        }
        let at = font_at(&reducer.reduced(place.glyphs.iter().map(String::as_str))?, &designspace, &place.location, &left_out)?;
        let source = MasterSource { master: place.master, intermediate: Some(layer_name(&place.location)) };
        let Target::Master(master) = at.default_target()? else {
            return Err(CompileError::NotYetImplemented("an intermediate source without a master"));
        };
        stroked.push(strokes::Drawn { font: drawn_from.len(), master, label: format!("the location {:?}", place.location.0) });
        drawn_from.push(at);
        intermediates.push((source, place.location));
    }
    let expanded = strokes::expand_strokes(&mut drawn_from, &stroked, &strokes::drawn_glyphs(prepared, &left_out), &mut notes)?;
    // Stroke pieces cross at their corners, and a flat one has a line of no length: neither may
    // be tidied away in one master only.
    options.components.keep_open_corners.extend(expanded.iter().cloned());
    options.cff.keep_closing = expanded;
    let mut drawn_from = drawn_from.into_iter();
    let expanded = drawn_from.next().ok_or(CompileError::NotYetImplemented("a designspace without sources"))?;
    for m in designspace.masters().iter().filter(|m| m.id != origin.id) {
        gather(&expanded, &Target::Master(m.id.clone()), Some(m.id.clone()), m.location.clone(), &options)?;
    }
    for ((at, (source, location)), drawn) in drawn_from.zip(intermediates).zip(stroked.iter().skip(designspace.masters().len())) {
        let resolved = gather(&at, &Target::Master(drawn.master.clone()), None, location, &options)?;
        sparse.push((source, at, resolved));
    }

    let split = if split_mixed {
        super::split_sources(font, prepared, &designspace, &origin.id, &glyph_sources, &mut sources, &mut options)?
    } else {
        SplitGlyphs::default()
    };
    let options = &options;

    // The masters are the sources a build interpolates, so no curve is sampled.
    let samples = super::hoi::Samples::default();
    let ctx = Outlines {
        designspace: &designspace,
        prepared,
        origin: &origin.id,
        sources: &sources,
        glyph_sources: &glyph_sources,
        samples: &samples,
        split: &split,
        flavour,
        keep_implied: true,
    };
    // The origin is compiled first: its outline stage makes the outlines of all masters.
    let mut shared: Option<Shared> = None;
    let mut fonts: Vec<(String, Compiled)> = Vec::new();
    let others = designspace.masters().iter().filter(|m| m.id != origin.id).map(|m| m.id.as_str());
    for id in std::iter::once(origin.id.as_str()).chain(others) {
        let slot = sources.iter().position(|s| s.master.as_deref() == Some(id)).map_or(0, |k| k.saturating_add(1));
        let target = Target::Master(id.to_string());
        let resolved = crate::drawing::resolve(&expanded, &target)?;
        let mut stage = |_: &Resolved,
                         glyphs: &[ResolvedGlyph],
                         settings: &Settings,
                         _: &glyphcraft_fea::Compiled,
                         warnings: &mut Vec<String>|
         -> Result<(Vec<Prepared>, crate::Extra), CompileError> {
            if shared.is_none() {
                shared = Some(Shared::build(&ctx, glyphs, settings, warnings)?);
            }
            let Some(made) = shared.as_mut() else { return Err(CompileError::NotYetImplemented("shared outlines")) };
            Ok((made.master(slot, &sources, glyphs, settings, warnings)?, crate::Extra::default()))
        };
        let options = crate::with_instance_feature_axes(options, font, &target);
        fonts.push((id.to_string(), crate::compile_stages_with(Some(font), resolved, flavour, &options, Some(&mut stage), None)?));
    }
    if let Some((_, first)) = fonts.first_mut() {
        notes.append(&mut first.warnings);
        first.warnings = notes;
    }

    let mut out: Vec<MasterFont> = Vec::with_capacity(fonts.len().saturating_add(sparse.len()));
    for source in masters(&designspace) {
        let Some(at) = fonts.iter().position(|(id, _)| *id == source.master) else { continue };
        out.push(MasterFont { source, compiled: fonts.swap_remove(at).1 });
    }
    let Some(mut shared) = shared else { return Ok(out) };
    let first_sparse = sources.len().saturating_sub(sparse.len());
    for (n, (source, at, resolved)) in sparse.into_iter().enumerate() {
        let k = first_sparse.saturating_add(n);
        if let Some(compiled) = shared.sparse(k.saturating_add(1), &sources, &at, &resolved, flavour, options)? {
            out.push(MasterFont { source, compiled });
        }
    }
    Ok(out)
}

/// `options` as an interpolatable master is compiled with them.
fn master_options(options: &Options) -> Options {
    let mut out = options.clone();
    out.remove_overlap = false;
    out.components.leave_overlapping = true;
    out.drop_implied_on_curves = false;
    out.use_my_metrics = false;
    out.hinting = crate::HintingOptions { autohint: false, strip: true };
    out.cff.specialise = false;
    out.subroutinize = Some(false);
    out.project = None;
    out.cid = crate::cid::CidOptions::default();
    if out.glyph_data.0.is_none()
        && let Ok(data) = glyphcraft_model::glyphdata::GlyphData::new()
    {
        out.glyph_data = crate::DataRef(Some(std::sync::Arc::new(data)));
    }
    out
}

/// The outlines of every glyph at all its sources, in the origin's glyph order.
struct Shared {
    index: HashMap<String, usize>,
    /// The origin's glyphs.
    glyphs: Vec<ResolvedGlyph>,
    outlines: Vec<Prepared>,
    /// Per glyph, its points at each of its sources.
    points: Vec<gvar::SourceOutlines>,
    /// CFF only: per glyph, its cubic contours at each of its sources.
    cubic: Vec<cff2::CubicSources>,
    /// Per glyph, which source each entry is: 0 the origin, k + 1 source k.
    slots: Vec<Vec<usize>>,
    models: gvar::Models,
    /// The source's filters for final contours.
    filters: OutlineFilters,
}

impl Shared {
    fn build(ctx: &Outlines<'_>, glyphs: &[ResolvedGlyph], settings: &Settings, warnings: &mut Vec<String>) -> Result<Self, CompileError> {
        let (outlines, points, cubic) = ctx.build(glyphs, settings, super::Programs::default(), None, None, warnings)?;
        let index: HashMap<&str, usize> = glyphs.iter().enumerate().map(|(i, g)| (g.name.as_str(), i)).collect();
        let mut slots = Vec::with_capacity(glyphs.len());
        let (_, own) = ctx.varying(glyphs, &index, &mut Vec::new());
        for ((g, made), ks) in glyphs.iter().zip(&points).zip(own) {
            let list: Vec<usize> = std::iter::once(0).chain(ks.into_iter().map(|k| k.saturating_add(1))).collect();
            if list.len() != made.points.len() {
                return Err(CompileError::Glyph { glyph: g.name.clone(), message: "its sources could not be matched with the masters".into() });
            }
            slots.push(list);
        }
        Ok(Self {
            index: glyphs.iter().enumerate().map(|(i, g)| (g.name.clone(), i)).collect(),
            glyphs: glyphs.to_vec(),
            outlines,
            points,
            cubic,
            slots,
            models: gvar::Models::default(),
            filters: OutlineFilters::of(Some(ctx.prepared), ctx.origin, false),
        })
    }

    /// The outlines of `glyphs` (the final order of the source `slot`) with the points all sources share.
    fn master(
        &mut self,
        slot: usize,
        sources: &[Source],
        glyphs: &[ResolvedGlyph],
        settings: &Settings,
        warnings: &mut Vec<String>,
    ) -> Result<Vec<Prepared>, CompileError> {
        // A glyph the origin's order lacks has no other source to agree with.
        let alone = if glyphs.iter().all(|g| self.index.contains_key(&g.name)) {
            Vec::new()
        } else {
            outline::prepare_filtered(glyphs, settings, &self.filters, &HashSet::new(), warnings)?
        };
        glyphs
            .iter()
            .enumerate()
            .map(|(i, g)| match self.index.get(&g.name).copied() {
                Some(at) => self.outline(at, slot, sources, g),
                None => Ok(alone.get(i).cloned().unwrap_or(Prepared::Empty)),
            })
            .collect()
    }

    /// The outline of glyph `at` (an index into the origin's order) at `slot`, where it is `g`.
    fn outline(&mut self, at: usize, slot: usize, sources: &[Source], g: &ResolvedGlyph) -> Result<Prepared, CompileError> {
        let (Some(outline), Some(made), Some(slots)) = (self.outlines.get(at), self.points.get(at), self.slots.get(at)) else {
            return Ok(Prepared::Empty);
        };
        let own = slots.iter().position(|s| *s == slot);
        let here = slot.checked_sub(1).and_then(|k| sources.get(k)).map_or(&[][..], |s| s.normalized.as_slice());
        let models = &mut self.models;
        // The values at this source, or what the sources interpolate to there.
        let mut at_slot = |values: &[Vec<f64>]| -> Vec<f64> {
            let first = || values.first().cloned().unwrap_or_default();
            match own {
                Some(p) => values.get(p).cloned().unwrap_or_else(first),
                None if made.locations.len() < 2 => first(),
                None => match models.get(&made.locations).map(|m| m.interpolate(here, values)) {
                    Ok(Ok(v)) => v,
                    _ => first(),
                },
            }
        };
        if let Some(cubic) = self.cubic.get(at) {
            let values: Vec<Vec<f64>> = cubic.paths.iter().map(|paths| coordinates(paths)).collect();
            let path = cubic.paths.first().map(|paths| reshaped(paths, &at_slot(&values))).unwrap_or_default();
            return Ok(if path.elements().is_empty() { Prepared::Empty } else { Prepared::Simple(path) });
        }
        let pairs = |flat: Vec<f64>| -> Vec<(f64, f64)> { flat.as_chunks().0.iter().map(|&[x, y]| (x, y)).collect() };
        Ok(match outline {
            Prepared::Empty => Prepared::Empty,
            Prepared::Composite { .. } if own.is_some() => outline::composite(g)?,
            Prepared::Composite { components, .. } => {
                let values: Vec<Vec<f64>> = made.points.iter().map(|ps| ps.iter().flat_map(|p| [p.0, p.1]).collect()).collect();
                Prepared::Composite { components: moved(components, &pairs(at_slot(&values))), overlaps: false }
            }
            Prepared::Points(simple) => {
                let values: Vec<Vec<f64>> = made.points.iter().map(|ps| ps.iter().flat_map(|p| [p.0, p.1]).collect()).collect();
                Prepared::Points(with_points(simple, &pairs(at_slot(&values))))
            }
            Prepared::Cubic(c) => {
                let values: Vec<Vec<f64>> = made.points.iter().map(|ps| ps.iter().flat_map(|p| [p.0, p.1]).collect()).collect();
                Prepared::Cubic(CubicGlyph { glyph: with_points(&c.glyph, &pairs(at_slot(&values))), cubic: c.cubic.clone() })
            }
            Prepared::Simple(path) => Prepared::Simple(path.clone()),
        })
    }

    /// The sparse font of the intermediate source `slot` (see the module notes); `None` when no
    /// glyph of the font has a layer there. `at` is the font interpolated there and `resolved` its
    /// resolved form.
    fn sparse(
        &mut self,
        slot: usize,
        sources: &[Source],
        at: &Font,
        resolved: &Resolved,
        flavour: Flavour,
        options: &Options,
    ) -> Result<Option<Compiled>, CompileError> {
        let Some(source) = slot.checked_sub(1).and_then(|k| sources.get(k)) else { return Ok(None) };
        let own: Vec<usize> = self.slots.iter().enumerate().filter(|(i, s)| *i > 0 && s.contains(&slot)).map(|(i, _)| i).collect();
        if own.is_empty() {
            return Ok(None);
        }
        let mut drawn: HashMap<usize, (ResolvedGlyph, Prepared)> = HashMap::new();
        let mut bases: HashSet<usize> = HashSet::new();
        for &i in &own {
            let Some((_, g)) = self.glyphs.get(i).and_then(|g| source.glyph(&g.name)) else { continue };
            let outline = self.outline(i, slot, sources, g)?;
            if let Prepared::Composite { components, .. } = &outline {
                bases.extend(components.iter().filter_map(|c| self.index.get(&c.base).copied()));
            }
            drawn.insert(i, (g.clone(), outline));
        }
        let mut order = Vec::new();
        let mut outlines = Vec::new();
        for (i, g) in self.glyphs.iter().enumerate() {
            if let Some((g, outline)) = drawn.remove(&i) {
                order.push(g);
                outlines.push(outline);
            } else if i == 0 || bases.contains(&i) {
                let empty = ResolvedGlyph::new(g.name.clone(), NO_SOURCE_ADVANCE);
                order.push(ResolvedGlyph {
                    production_name: g.production_name.clone(),
                    category: g.category.clone(),
                    sub_category: g.sub_category.clone(),
                    ..empty
                });
                outlines.push(Prepared::Empty);
            }
        }
        let mut warnings = Vec::new();
        let bytes = crate::build::assemble(
            Some(at),
            resolved,
            &order,
            &outlines,
            flavour,
            false,
            &crate::layout::LayoutTables::default(),
            None,
            &[],
            &crate::Extra::default(),
            options,
            &mut warnings,
        )?;
        Ok(Some(Compiled {
            bytes: sparse_tables(&bytes, flavour)?,
            glyph_order: order.into_iter().map(|g| g.name).collect(),
            warnings,
            feature_code: None,
        }))
    }
}

/// The tables of a compiled sparse font that it keeps. The underline values of its `post` are the
/// ones fontTools' `varLib` reads as "no source of `MVAR`".
fn sparse_tables(bytes: &[u8], flavour: Flavour) -> Result<Vec<u8>, CompileError> {
    let bad = |message: String| CompileError::Table { table: "glyf", message };
    let font = FontRef::new(bytes).map_err(|e| bad(format!("the sparse master cannot be read back: {e}")))?;
    let mut builder = FontBuilder::new();
    for tag in SPARSE_TABLES.map(Tag::new) {
        if tag == Tag::new(b"post") && flavour == Flavour::Cff {
            continue;
        }
        let Some(data) = font.table_data(tag) else { continue };
        let mut data = data.as_bytes().to_vec();
        if tag == Tag::new(b"post")
            && let Some(underline) = data.get_mut(8..12)
        {
            underline.copy_from_slice(&[0x80, 0, 0x80, 0]);
        }
        builder.add_raw(tag, data);
    }
    Ok(builder.build())
}

/// Every coordinate of `paths`, in drawing order.
fn coordinates(paths: &[BezPath]) -> Vec<f64> {
    paths.iter().flat_map(outline::points).flat_map(|p| [p.x, p.y]).collect()
}

/// `paths` as one path, with its coordinates replaced by `values` in drawing order.
fn reshaped(paths: &[BezPath], values: &[f64]) -> BezPath {
    let mut values = values.as_chunks().0.iter();
    let mut next = |p: Point| values.next().map_or(p, |&[x, y]| Point::new(x, y));
    let mut out = BezPath::new();
    for el in paths.iter().flat_map(|p| p.elements()) {
        out.push(match *el {
            PathEl::MoveTo(p) => PathEl::MoveTo(next(p)),
            PathEl::LineTo(p) => PathEl::LineTo(next(p)),
            PathEl::QuadTo(a, p) => PathEl::QuadTo(next(a), next(p)),
            PathEl::CurveTo(a, b, p) => PathEl::CurveTo(next(a), next(b), next(p)),
            PathEl::ClosePath => PathEl::ClosePath,
        });
    }
    out
}

/// `components` placed at `offsets`.
fn moved(components: &[ResolvedComponent], offsets: &[(f64, f64)]) -> Vec<ResolvedComponent> {
    components
        .iter()
        .zip(offsets)
        .map(|(c, &(x, y))| {
            let [a, b, d, e, ..] = c.transform.as_coeffs();
            ResolvedComponent { base: c.base.clone(), transform: Affine::new([a, b, d, e, x, y]), reversed: c.reversed }
        })
        .collect()
}

/// `simple` with its points at `values`, in order.
fn with_points(simple: &SimpleGlyph, values: &[(f64, f64)]) -> SimpleGlyph {
    let mut values = values.iter().copied();
    let mut contours = Vec::with_capacity(simple.contours.len());
    for c in &simple.contours {
        let points: Vec<CurvePoint> = c
            .iter()
            .map(|p| {
                let (x, y) = values.next().unwrap_or((f64::from(p.x), f64::from(p.y)));
                CurvePoint::new(i16_of(x), i16_of(y), p.on_curve)
            })
            .collect();
        contours.push(Contour::from(points));
    }
    let mut out = simple.clone();
    out.contours = contours;
    out.overlaps = false;
    out.recompute_bounding_box();
    out
}
