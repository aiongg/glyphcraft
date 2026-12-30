//! What an export draws where a glyph has no drawing of a master that counts, and the warnings that say so.
//!
//! Rows: `glyph.setSourceActive`, `file.exportStatic`, `file.exportVariable`.
//!
//! A glyph can have no layer for a master, or have the drawing left out of interpolation. Its other drawings then make the
//! shape there. Where none of them leads towards the master, the shape is the default's again, in part or altogether:
//! with Bold left out, Bold Condensed says nothing about Bold. The static and the variable font do the same, and both say:
//! - a missing layer always, whatever is drawn there;
//! - a drawing left out, where the shape goes back towards the default. Where the others lead on, leaving it out does what it
//!   is for, and only a font made of the master itself says so ([`Target::Master`]);
//! - a master that is a layer of a UFO holds few glyphs on purpose, so it is as one with every other drawing left out. Where it
//!   lies beyond the drawings a glyph uses, the glyph has to be drawn there all the same, and the layer counts as missing. Along an axis
//!   on which its drawings do not change it is as the designer left it.
//!
//! Each warning is one line per master and kind, with the first [`MAX_NAMED`] glyphs. Named are the glyphs that export and
//! what is drawn in them. A glyph without a layer in the default master cannot be interpolated at all; the compile
//! names it elsewhere.
//!
//! A corner, cap, segment, brush, smart or pinned component is drawn into the paths of a glyph before that is interpolated,
//! so what it reads must have its drawings in every master first, whatever the style ([`with_parts_drawn`]).
//!
//! A static font at a master that gives only its own glyphs has no others: there a glyph without a layer is not exported.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_interp::designspace::MasterInfo;
use glyphcraft_interp::left_out::{is_sparse, past_the_used};
use glyphcraft_interp::regions::sub_space_locations;
use glyphcraft_interp::sources::{is_inactive, with_these_interpolated};
use glyphcraft_interp::{Designspace, GlyphSources, InterpError, InterpOptions, Location, Source, instance};
use glyphcraft_model::attach::used_glyph;
use glyphcraft_model::pinned::is_redirected;
use glyphcraft_model::{Font, Glyph, GlyphTable, Instance, Layer, Master, Shape, Target, noun};

use crate::var::strokes::drawn_glyphs;
use crate::{CompileError, Options, export_params, left_out};

/// Most glyphs one warning names.
const MAX_NAMED: usize = 12;

/// Coordinates closer than this are one place.
const SAME_PLACE: f64 = 1e-6;

/// The drawings go back towards the default where they stand for less than this part of the way to a place.
const WHOLE_WAY: f64 = 0.99;

/// What a glyph looks like at a place where it has no drawing that counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum There<'d> {
    /// Its other drawings lead there.
    Led,
    /// It is drawn as in this master.
    As(&'d str),
    /// It has gone back some of the way to the default.
    Back,
}

/// What `weights`, by layer id, draw at `at`; `None` where one drawing that stands there is all of it.
///
/// Drawings that lead to a place stand there on average. Where they do not reach it, the model gives the rest of the weight to
/// those nearer the default. At a `sparse` master only the axes count along which the drawings of the glyph change.
fn there<'d>(designspace: &'d Designspace, sources: &GlyphSources, weights: &[(String, f64)], at: &Location, sparse: bool) -> Option<There<'d>> {
    let all: HashMap<&str, &Source> =
        sources.alternates.iter().flat_map(|set| &set.sources).chain(&sources.main).map(|s| (s.layer_id.as_str(), s)).collect();
    let used: Vec<(&Source, f64)> =
        weights.iter().filter(|(_, w)| w.abs() > SAME_PLACE).filter_map(|(id, w)| Some((*all.get(id.as_str())?, *w))).collect();
    let near = |a: &Location, b: &Location| a.0.iter().zip(&b.0).all(|(a, b)| (a - b).abs() <= SAME_PLACE);
    let single = match used.as_slice() {
        [(source, _)] => Some(*source),
        _ => None,
    };
    if single.is_some_and(|s| near(&s.location, at)) {
        return None;
    }
    let short = designspace.axes().iter().enumerate().any(|(i, axis)| {
        let from_default = |l: &Location| l.0.get(i).map_or(0.0, |v| v - axis.internal.default);
        let whole = from_default(at);
        let reached: f64 = used.iter().map(|(s, w)| w * from_default(&s.location)).sum();
        let changes = || all.values().any(|s| from_default(&s.location).abs() > SAME_PLACE);
        whole.abs() > SAME_PLACE && reached / whole < WHOLE_WAY && (!sparse || changes())
    });
    if !short {
        return Some(There::Led);
    }
    let master = single.filter(|s| s.is_master).and_then(|s| designspace.master(&s.master));
    Some(master.map_or(There::Back, |m| There::As(&m.label)))
}

/// Why a glyph has no drawing of a master that counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Why {
    /// It has no layer for it.
    Missing,
    /// Its drawing is left out of interpolation, or the master holds only some glyphs.
    LeftOut,
}

/// Why a glyph has no layer for `master`, which is `sparse` or not.
fn without_layer(designspace: &Designspace, sparse: bool, sources: &GlyphSources, master: &MasterInfo) -> Why {
    if sparse && !past_the_used(designspace, sources, &master.location) { Why::LeftOut } else { Why::Missing }
}

/// The masters of `designspace` without a drawing of `glyph` that counts.
fn gaps<'d>(designspace: &'d Designspace, sparse: &HashSet<&str>, glyph: &Glyph, sources: &GlyphSources) -> Vec<(&'d MasterInfo, Why)> {
    let gap = |m: &'d MasterInfo| {
        let is_sparse = sparse.contains(m.id.as_str());
        match glyph.layer(&m.id) {
            None => Some((m, without_layer(designspace, is_sparse, sources, m))),
            Some(_) if sources.main.iter().any(|s| s.is_master && s.master == m.id) => None,
            Some(_) => Some((m, Why::LeftOut)),
        }
    };
    designspace.masters().iter().filter_map(gap).collect()
}

/// The glyphs of each warning, by master, kind and what is drawn there, in the order they were found.
#[derive(Default)]
struct Found<'d>(Vec<((&'d str, Why, There<'d>), Vec<String>)>);

impl<'d> Found<'d> {
    fn add(&mut self, master: &'d MasterInfo, why: Why, there: There<'d>, glyph: &str) {
        if why == Why::LeftOut && there == There::Led {
            return;
        }
        self.name(master, why, there, glyph);
    }

    /// [`Found::add`] that also names a glyph whose left-out drawing the others make up for.
    fn name(&mut self, master: &'d MasterInfo, why: Why, there: There<'d>, glyph: &str) {
        let key = (master.label.as_str(), why, there);
        match self.0.iter_mut().find(|(k, _)| *k == key) {
            Some((_, names)) => names.push(glyph.to_string()),
            None => self.0.push((key, vec![glyph.to_string()])),
        }
    }

    /// Adds the warnings to `warnings`, the masters in the order of `designspace`. One that several styles share is there once.
    fn warn(self, designspace: &Designspace, warnings: &mut Vec<String>) {
        let mut found = self.0;
        found.sort_by_key(|((master, ..), _)| designspace.masters().iter().position(|m| m.label == *master));
        let default = designspace.origin().map_or("", |m| m.label.as_str());
        for ((master, why, there), names) in found {
            let warning = warning(master, why, there, default, &names);
            if !warnings.contains(&warning) {
                warnings.push(warning);
            }
        }
    }
}

fn warning(master: &str, why: Why, there: There, default: &str, names: &[String]) -> String {
    let n = names.len();
    let mut list = names.iter().take(MAX_NAMED).map(String::as_str).collect::<Vec<_>>().join(", ");
    if n > MAX_NAMED {
        list.push_str(", …");
    }
    match (why, there) {
        (_, There::Led) => {
            let glyphs = match why {
                Why::Missing => noun(n, "glyph has no layer for master", "glyphs have no layer for master"),
                Why::LeftOut => noun(n, "glyph has no drawing in use for master", "glyphs have no drawing in use for master"),
            };
            let drawn = noun(n, "and is drawn from its other masters", "and are drawn from their other masters");
            format!("{n} {glyphs} `{master}` {drawn}: {list}")
        }
        (Why::Missing, There::As(other)) => {
            let glyphs = noun(n, "glyph has no layer for master", "glyphs have no layer for master");
            let drawn = noun(n, "and is drawn there as in", "and are drawn there as in");
            format!("{n} {glyphs} `{master}` {drawn} `{other}`, since no other drawing leads there: {list}")
        }
        (Why::Missing, There::Back) => {
            let glyphs = noun(n, "glyph has no layer for master", "glyphs have no layer for master");
            let drawn = noun(n, "and goes back towards the default", "and go back towards the default");
            format!("{n} {glyphs} `{master}` {drawn}, `{default}`, since no other drawing leads there: {list}")
        }
        (Why::LeftOut, There::As(other)) => {
            let glyphs = noun(n, "glyph has no drawing in use for master", "glyphs have no drawing in use for master");
            let drawn = noun(n, "and is drawn there as in", "and are drawn there as in");
            format!("{n} {glyphs} `{master}` {drawn} `{other}`, since no other drawing leads there: {list}")
        }
        (Why::LeftOut, There::Back) => {
            let glyphs = noun(n, "glyph has no drawing in use for master", "glyphs have no drawing in use for master");
            let drawn = noun(n, "and goes back towards the default", "and go back towards the default");
            format!("{n} {glyphs} `{master}` {drawn}, `{default}`, since no other drawing leads there: {list}")
        }
    }
}

fn export_layers(glyph: &Glyph) -> impl Iterator<Item = &Layer> {
    glyph.layers.iter().filter(|l| !l.is_backup_layer())
}

/// The glyphs that hints of `layer` fit into its paths.
fn fitted_in(layer: &Layer) -> impl Iterator<Item = &str> {
    layer.info.hints.iter().filter_map(used_glyph).map(|(_, name)| name)
}

/// The glyphs drawn in `glyph` as components or fitted into its paths.
fn drawn_in(glyph: &Glyph) -> impl Iterator<Item = &str> {
    export_layers(glyph).flat_map(|l| {
        let components = l.shapes.iter().filter_map(|s| if let Shape::Component(c) = s { Some(c.glyph.as_str()) } else { None });
        components.chain(fitted_in(l))
    })
}

/// The glyphs that [`glyphcraft_model::smart_stuff::draw_smart_stuff`] reads to draw them into others, and what is drawn in those.
fn parts(font: &Font) -> HashSet<&str> {
    let mut open: Vec<&str> = Vec::new();
    for layer in font.glyphs.iter().flat_map(|g| export_layers(g)) {
        open.extend(fitted_in(layer));
        open.extend(layer.shapes.iter().filter_map(|s| {
            let Shape::Component(c) = s else { return None };
            let smart = || font.glyph(&c.glyph).is_some_and(|base| !base.info.parts.is_empty());
            (smart() || is_redirected(font, c, layer)).then_some(c.glyph.as_str())
        }));
    }
    let mut found = HashSet::new();
    while let Some(name) = open.pop() {
        if found.insert(name) {
            open.extend(font.glyph(name).into_iter().flat_map(|g| drawn_in(g)));
        }
    }
    found
}

/// `font` with the drawings that are missing or left out drawn in the glyphs that are drawn into others ([`parts`]), as
/// the variable font has them; `None` when there are none. Where they cannot be drawn the glyph stays as it is, and the note on
/// what could not be fitted says so.
pub fn with_parts_drawn(font: &Font) -> Option<Font> {
    let incomplete = |g: &Arc<Glyph>| g.layers.iter().any(is_inactive) || font.masters.iter().any(|m| g.layer(&m.id).is_none());
    // Without axes nothing stands between the masters.
    if font.axes.is_empty() || !font.glyphs.iter().any(incomplete) {
        return None;
    }
    let parts = parts(font);
    if !font.glyphs.iter().any(|g| parts.contains(g.name.as_str()) && incomplete(g)) {
        return None;
    }
    let linear = InterpOptions { hoi: false, ..InterpOptions::default() };
    let mut out: Option<Font> = None;
    for place in sub_space_locations(font).ok()? {
        let from = out.as_ref().unwrap_or(font);
        let Ok(designspace) = Designspace::for_discrete(from, &place) else { continue };
        if let Ok(Some(drawn)) = with_these_interpolated(from, &designspace, &linear, |name| parts.contains(name)) {
            out = Some(drawn);
        }
    }
    out
}

/// The space a static style is interpolated in.
struct Style {
    /// From the declared origin, at the style's values of the discrete axes.
    declared: Designspace,
    /// From another master, where the declared origin leaves a gap ([`Designspace::for_static`]).
    anchored: Option<Designspace>,
    place: Location,
}

impl Style {
    fn of(font: &Font, index: usize) -> Option<Style> {
        let at = font.instances.get(index)?.location.in_order(&font.axes);
        let (space, moved) = Designspace::for_static(font, &at).ok()?;
        let (declared, anchored) = if moved.is_some() { (Designspace::for_discrete(font, &at).ok()?, Some(space)) } else { (space, None) };
        let place = declared.instance_location(font, index).ok()?;
        Some(Style { declared, anchored, place })
    }

    /// What a static style at `place` has of the glyph of `sources`, which are in the declared space ([`there`]).
    fn there(&self, font: &Font, sources: &GlyphSources, place: &Location, sparse: bool, options: &InterpOptions) -> Option<There<'_>> {
        let starts = |space: &Designspace| space.origin().is_some_and(|o| sources.main.iter().any(|s| s.is_master && s.master == o.id));
        // As `instance::interpolate_layer` picks between the two.
        let space = self.anchored.as_ref().filter(|a| starts(a) || !starts(&self.declared)).unwrap_or(&self.declared);
        let weights = instance::source_weights_in(font, space, sources, place, options).ok()?;
        there(&self.declared, sources, &weights, place, sparse)
    }
}

/// The glyphs whose drawing the export of `font` at `target` reads, by source name: those it exports after Export, Keep and
/// Remove Glyphs, and what is drawn in them or fitted into them in any layer.
fn read_by_export(font: &Font, target: &Target, options: &Options) -> HashSet<String> {
    let read = || -> Result<HashSet<String>, CompileError> {
        let (names, edited) = export_params::exported_set(font, font.resolve(target)?, options)?;
        Ok(left_out::reached(&names, &edited, left_out::exported(&names, &edited).collect(), |name, bases| {
            bases.extend(font.glyph(name).into_iter().flat_map(|g| drawn_in(g)).map(str::to_string));
        }))
    };
    // What keeps the lists from being read stops the compile, which says so.
    read().unwrap_or_else(|_| drawn_glyphs(font, &HashSet::new()))
}

/// The glyphs to look at: those of [`read_by_export`] that lack a layer for a master of `designspace` or have a drawing left out.
fn candidates<'f>(font: &'f Font, designspace: &Designspace, read: impl FnOnce() -> HashSet<String>) -> Vec<&'f Arc<Glyph>> {
    let incomplete = |g: &&Arc<Glyph>| g.layers.iter().any(is_inactive) || designspace.masters().iter().any(|m| g.layer(&m.id).is_none());
    let mut out: Vec<&Arc<Glyph>> = font.glyphs.iter().filter(incomplete).collect();
    if !out.is_empty() {
        let read = read();
        out.retain(|g| read.contains(&g.name));
    }
    out
}

fn sparse_masters<'d>(font: &Font, designspace: &'d Designspace) -> HashSet<&'d str> {
    designspace.masters().iter().map(|m| m.id.as_str()).filter(|id| is_sparse(font, id)).collect()
}

/// Warns about the variable font of `font` in `designspace`, before
/// [`glyphcraft_interp::sources::with_inactive_interpolated`] draws what is missing.
pub(crate) fn warn_variable(font: &Font, designspace: &Designspace, options: &Options, warnings: &mut Vec<String>) {
    let Some(origin) = designspace.origin() else { return };
    let glyphs = candidates(font, designspace, || read_by_export(font, &Target::Master(origin.id.clone()), options));
    if glyphs.is_empty() {
        return;
    }
    let sparse = sparse_masters(font, designspace);
    let options = InterpOptions::default();
    let mut found = Found::default();
    for glyph in glyphs {
        let Ok(sources) = GlyphSources::of(font, designspace, &glyph.name) else { continue };
        for (master, why) in gaps(designspace, &sparse, glyph, &sources) {
            let Ok(weights) = instance::source_weights_in(font, designspace, &sources, &master.location, &options) else { continue };
            if let Some(there) = there(designspace, &sources, &weights, &master.location, sparse.contains(master.id.as_str())) {
                found.add(master, why, there, &glyph.name);
            }
        }
    }
    found.warn(designspace, warnings);
}

/// Warns about the static instance at `index` of `font`, which is interpolated: `made` is its font. Between the masters a glyph is
/// named with the nearest master it has no drawing for, where both there and at the instance it goes back towards the default.
pub(crate) fn warn_static(font: &Font, made: &Font, index: usize, options: &Options, warnings: &mut Vec<String>) {
    let Some(style) = Style::of(font, index) else { return };
    let (designspace, at) = (&style.declared, &style.place);
    let glyphs = candidates(font, designspace, || read_by_export(made, &Target::Instance(index), options));
    let by_hand = font.instances.get(index).is_some_and(|i| i.manual_interpolation && !i.interpolation.is_empty());
    if glyphs.is_empty() || by_hand {
        return;
    }
    let Ok(options) = instance::options_for(font, index) else { return };
    let sparse = sparse_masters(font, designspace);
    let distance = |m: &MasterInfo| -> f64 {
        let part = |((a, b), axis): ((&f64, &f64), &glyphcraft_interp::designspace::AxisInfo)| {
            let (lowest, highest) = axis.internal_span();
            if highest > lowest { (a - b).abs() / (highest - lowest) } else { 0.0 }
        };
        m.location.0.iter().zip(&at.0).zip(designspace.axes()).map(part).sum()
    };
    let mut found = Found::default();
    for glyph in glyphs {
        let Ok(sources) = GlyphSources::of(font, designspace, &glyph.name) else { continue };
        let drawn_at = |place: &Location, sparse: bool| style.there(font, &sources, place, sparse, &options);
        let at_gap = |m: &MasterInfo| drawn_at(&m.location, sparse.contains(m.id.as_str()));
        let Some(here) = drawn_at(at, false) else { continue };
        let mut gaps = gaps(designspace, &sparse, glyph, &sources);
        if let Some((master, why)) = gaps.iter().find(|(m, _)| distance(m) <= SAME_PLACE) {
            found.add(master, *why, at_gap(master).unwrap_or(here), &glyph.name);
        } else if here != There::Led {
            gaps.sort_by(|a, b| distance(a.0).total_cmp(&distance(b.0)));
            let back = |(m, _): &&(&MasterInfo, Why)| at_gap(m).is_some_and(|there| there != There::Led);
            if let Some((master, why)) = gaps.iter().find(back) {
                found.add(master, *why, here, &glyph.name);
            }
        }
    }
    found.warn(designspace, warnings);
}

/// `font` with one more instance, last, where `master` stands.
fn with_style_at(font: &Font, master: &Master) -> Font {
    let mut out = font.clone();
    let style = Instance { name: master.name.clone(), location: master.location.clone(), exports: false, ..Instance::default() };
    Arc::make_mut(&mut out.instances).push(style);
    out
}

/// `font` with a layer for each glyph drawn in it that has none for the master `target` is or stands at,
/// interpolated from its others as the variable font has it there; `None` when there is nothing to draw. For an
/// instance that takes its drawings from that master ([`crate::needs_instance_font`] is `None`). A glyph that cannot
/// be interpolated gets none, and is written empty with a warning.
///
/// In a font made of a master itself, a drawing that is left out is replaced the same way, so the font has the shape a style
/// there has. One that cannot be interpolated keeps its drawing.
pub fn with_missing_drawn(font: &Font, target: &Target, options: &Options, warnings: &mut Vec<String>) -> Result<Option<Font>, CompileError> {
    let (master, instance) = match target {
        Target::Instance(index) => {
            let Some(inst) = font.instances.get(*index).filter(|i| i.kind.is_none()) else { return Ok(None) };
            (font.master_at(&inst.location.in_order(&font.axes)), Some(*index))
        }
        Target::Master(id) => (font.master(id).ok(), None),
    };
    let Some(master) = master else { return Ok(None) };
    let to_draw = |g: &Glyph| g.layer(&master.id).is_none_or(|l| instance.is_none() && is_inactive(l));
    // Such a master gives the font its own glyphs only.
    if font.axes.is_empty() || master.own_layer().is_some() || font.gives_only_glyphs(master) || !font.glyphs.iter().any(|g| to_draw(g)) {
        return Ok(None);
    }
    let followed = crate::followers::of(font, options.glyph_data.0.as_ref());
    let font = followed.as_ref().unwrap_or(font);
    let styled = match instance {
        Some(_) => None,
        None => Some(with_style_at(font, master)),
    };
    let index = instance.unwrap_or(font.instances.len());
    let written = font;
    let font = styled.as_ref().unwrap_or(font);
    let (Ok(whole), Some(style)) = (Designspace::new(font), Style::of(font, index)) else { return Ok(None) };
    let designspace = &style.declared;
    let read = read_by_export(font, target, options);
    let (Ok(at), Ok(options)) = (whole.instance_location(font, index), instance::options_for(font, index)) else { return Ok(None) };
    let sparse = is_sparse(font, &master.id);
    let mut found = Found::default();
    let mut changed = false;
    let mut glyphs = Vec::with_capacity(font.glyphs.len());
    for g in font.glyphs.iter() {
        crate::check_stop()?;
        glyphs.push(Arc::clone(g));
        if !to_draw(g) || !read.contains(&g.name) {
            continue;
        }
        let Ok(sources) = GlyphSources::of(font, &whole, &g.name) else { continue };
        let mut layer = match instance::interpolate_layer(font, &sources, &at, &options) {
            Ok(layer) => layer,
            Err(e @ (InterpError::Cancelled | InterpError::LimitExceeded { .. })) => return Err(e.into()),
            Err(_) => continue,
        };
        layer.id.clone_from(&master.id);
        layer.master.clone_from(&master.id);
        let mut with_layer = Glyph::clone(g);
        let left_out = with_layer.layers.iter().position(|l| l.id == master.id);
        match left_out.and_then(|i| with_layer.layers.get_mut(i)) {
            Some(old) => *old = layer,
            None => with_layer.layers.push(layer),
        }
        if let Some(slot) = glyphs.last_mut() {
            *slot = Arc::new(with_layer);
        }
        changed = true;
        let Ok(sources) = GlyphSources::of(font, designspace, &g.name) else { continue };
        if let (Some(info), Some(there)) = (designspace.master(&master.id), style.there(font, &sources, &style.place, sparse, &options)) {
            if left_out.is_some() {
                found.name(info, Why::LeftOut, there, &g.name);
            } else {
                found.add(info, without_layer(designspace, sparse, &sources, info), there, &g.name);
            }
        }
    }
    found.warn(designspace, warnings);
    if !changed {
        return Ok(followed);
    }
    let mut out = written.clone();
    out.glyphs = GlyphTable::from_glyphs(glyphs);
    Ok(Some(out))
}
