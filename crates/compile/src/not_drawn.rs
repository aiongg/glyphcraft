//! What an export draws where a glyph has no drawing of a master that counts, and the warnings that say so.
//!
//! Rows: `glyph.setSourceActive`, `file.exportStatic`, `file.exportVariable`.
//!
//! A glyph can have no layer for a master, or have the drawing left out of interpolation. Its other drawings then make the
//! shape there. Where none of them leads towards the master, the shape is the default's again, in part or altogether:
//! with Bold left out, Bold Condensed says nothing about Bold. The static and the variable font do the same, and both say:
//! - a missing layer always, whatever is drawn there;
//! - a drawing left out, where the shape goes back towards the default. Where the others lead on, leaving it out does what it
//!   is for;
//! - a master that is a layer of a UFO holds few glyphs on purpose, so it is as one with every other drawing left out. Where it
//!   lies beyond the drawings a glyph uses, the glyph has to be drawn there all the same, and the layer counts as missing. Along an axis
//!   on which its drawings do not change it is as the designer left it.
//!
//! Each warning is one line per master and kind, with the first [`MAX_NAMED`] glyphs. Named are the glyphs that export and
//! what is drawn in them. A glyph without a layer in the default master cannot be interpolated at all; the compile
//! names it elsewhere.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_interp::designspace::MasterInfo;
use glyphcraft_interp::left_out::{is_sparse, past_the_used};
use glyphcraft_interp::sources::is_inactive;
use glyphcraft_interp::{Designspace, GlyphSources, InterpError, InterpOptions, Location, Source, instance};
use glyphcraft_model::{Font, Glyph, GlyphTable, Shape, Target, noun};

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
            let glyphs = noun(n, "glyph has no layer for master", "glyphs have no layer for master");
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

/// The glyphs whose drawing the export of `font` at `target` reads, by source name: those it exports after Export, Keep and
/// Remove Glyphs, and what is drawn in them in any layer.
fn read_by_export(font: &Font, target: &Target, options: &Options) -> HashSet<String> {
    let read = || -> Result<HashSet<String>, CompileError> {
        let (names, edited) = export_params::exported_set(font, font.resolve(target)?, options)?;
        Ok(left_out::reached(&names, &edited, left_out::exported(&names, &edited).collect(), |name, bases| {
            let shapes = font.glyph(name).into_iter().flat_map(|g| &g.layers).filter(|l| !l.is_backup_layer()).flat_map(|l| &l.shapes);
            bases.extend(shapes.filter_map(|s| if let Shape::Component(c) = s { Some(c.glyph.clone()) } else { None }));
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
    let Ok(designspace) = Designspace::new(font) else { return };
    let glyphs = candidates(font, &designspace, || read_by_export(made, &Target::Instance(index), options));
    let by_hand = font.instances.get(index).is_some_and(|i| i.manual_interpolation && !i.interpolation.is_empty());
    if glyphs.is_empty() || by_hand {
        return;
    }
    let (Ok(at), Ok(options)) = (designspace.instance_location(font, index), instance::options_for(font, index)) else { return };
    let sparse = sparse_masters(font, &designspace);
    let distance = |m: &MasterInfo| -> f64 {
        let part = |((a, b), axis): ((&f64, &f64), &glyphcraft_interp::designspace::AxisInfo)| {
            let (lowest, highest) = axis.internal_span();
            if highest > lowest { (a - b).abs() / (highest - lowest) } else { 0.0 }
        };
        m.location.0.iter().zip(&at.0).zip(designspace.axes()).map(part).sum()
    };
    let mut found = Found::default();
    for glyph in glyphs {
        let Ok(sources) = GlyphSources::of(font, &designspace, &glyph.name) else { continue };
        let drawn_at = |place: &Location, sparse: bool| {
            let weights = instance::source_weights(font, &sources, place, &options).ok()?;
            there(&designspace, &sources, &weights, place, sparse)
        };
        let at_gap = |m: &MasterInfo| drawn_at(&m.location, sparse.contains(m.id.as_str()));
        let Some(here) = drawn_at(&at, false) else { continue };
        let mut gaps = gaps(&designspace, &sparse, glyph, &sources);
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
    found.warn(&designspace, warnings);
}

/// `font` with a layer for each glyph drawn in it that has none for the master the static instance `target` stands at,
/// interpolated from its others as the variable font has it there; `None` when there is nothing to draw. For an
/// instance that takes its drawings from that master ([`crate::needs_instance_font`] is `None`). A glyph that cannot
/// be interpolated gets none, and is written empty with a warning.
pub fn with_missing_drawn(font: &Font, target: &Target, options: &Options, warnings: &mut Vec<String>) -> Result<Option<Font>, CompileError> {
    let Target::Instance(index) = *target else { return Ok(None) };
    let Some(inst) = font.instances.get(index).filter(|i| i.kind.is_none()) else { return Ok(None) };
    let Some(master) = font.master_at(&inst.location.in_order(&font.axes)) else { return Ok(None) };
    // Such a master gives the font its own glyphs only.
    if master.own_layer().is_some() || font.gives_only_glyphs(master) || font.glyphs.iter().all(|g| g.layer(&master.id).is_some()) {
        return Ok(None);
    }
    let Ok(designspace) = Designspace::new(font) else { return Ok(None) };
    let read = read_by_export(font, target, options);
    let (Ok(at), Ok(options)) = (designspace.instance_location(font, index), instance::options_for(font, index)) else { return Ok(None) };
    let sparse = is_sparse(font, &master.id);
    let mut found = Found::default();
    let mut changed = false;
    let mut glyphs = Vec::with_capacity(font.glyphs.len());
    for g in font.glyphs.iter() {
        crate::check_stop()?;
        glyphs.push(Arc::clone(g));
        if g.layer(&master.id).is_some() || !read.contains(&g.name) {
            continue;
        }
        let Ok(sources) = GlyphSources::of(font, &designspace, &g.name) else { continue };
        let mut layer = match instance::interpolate_layer(font, &sources, &at, &options) {
            Ok(layer) => layer,
            Err(e @ (InterpError::Cancelled | InterpError::LimitExceeded { .. })) => return Err(e.into()),
            Err(_) => continue,
        };
        layer.id.clone_from(&master.id);
        layer.master.clone_from(&master.id);
        let mut with_layer = Glyph::clone(g);
        with_layer.layers.push(layer);
        if let Some(slot) = glyphs.last_mut() {
            *slot = Arc::new(with_layer);
        }
        changed = true;
        let Ok(weights) = instance::source_weights(font, &sources, &at, &options) else { continue };
        if let (Some(info), Some(there)) = (designspace.master(&master.id), there(&designspace, &sources, &weights, &at, sparse)) {
            found.add(info, without_layer(&designspace, sparse, &sources, info), there, &g.name);
        }
    }
    found.warn(&designspace, warnings);
    if !changed {
        return Ok(None);
    }
    let mut out = font.clone();
    out.glyphs = GlyphTable::from_glyphs(glyphs);
    Ok(Some(out))
}
