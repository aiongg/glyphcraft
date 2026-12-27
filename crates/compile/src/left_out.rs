//! Static instances of a font that has glyphs which cannot be interpolated
//! (`compatibility.exportBlocked`).
//!
//! An instance between the masters is interpolated before Export, Keep and Remove Glyphs are
//! applied, as their queries read the glyphs of the font that is compiled. So each glyph that cannot
//! be interpolated, whatever its own export flag, first gets a stand-in, a layer of one source
//! ([`glyphcraft_interp::instance::instance_font_with_stand_ins`]); then the lists are applied as
//! the compile applies them, and the instance is refused when a stand-in would reach the font. It
//! does so as an exported glyph, as a component of one at any depth (in colour layers too), and
//! through a token of feature code or of a name that reads the glyph (`${A:width}`).
//!
//! The variable font's check ([`crate::var::incompatible_glyphs`]) follows components with the same
//! [`reached`].
//!
//! Not looked at here:
//! - A feature rule that names a glyph left out goes with it ([`crate::layout`]), so it needs no
//!   drawing.
//! - Metrics keys: the compiler takes the stored widths and evaluates no key, so an exported glyph
//!   whose key names a glyph left out has all it needs.
//! - Corners, caps, segments, brushes, and smart and pinned components are drawn into each master
//!   before it is interpolated ([`crate::prepare_source`]), so their own glyphs do not have to be.
//!   One that could not be drawn is still a component, and counts as one.
//! - A component that a Remove Glyphs entry `export=0` drops is not in the font.

use std::collections::{HashMap, HashSet};

use glyphcraft_components::propagate::{needs_layers, pass_part_anchors};
use glyphcraft_features::tokens::{token_glyph, token_ranges};
use glyphcraft_fontinfo::tokens::{has_tokens, keys};
use glyphcraft_interp::astray::AstrayPath;
use glyphcraft_interp::instance::StandIn;
use glyphcraft_interp::{InterpError, Mismatch};
use glyphcraft_model::plist::Value;
use glyphcraft_model::{Font, PropertyValue, Resolved, Shape, Target};

use crate::preflight::SharedCode;
use crate::{CompileError, Options, export_params, interpolated_source};

/// The instance font of a font as stored and, when asked for, as prepared.
pub(crate) type Pair = (Font, Option<Font>);

/// The instance fonts of the static instance at `index`: of `font`, and of `prepared` when it is a
/// font of its own. `asked`: a glyph whose drawing the caller reads whether it exports or not.
/// Refused with the first glyph, in glyph order, that cannot be interpolated and that the export
/// needs.
pub(crate) fn instance_pair(
    font: &Font,
    prepared: Option<&Font>,
    index: usize,
    options: &Options,
    asked: Option<&str>,
    warnings: &mut Vec<String>,
) -> Result<Pair, CompileError> {
    let mut notes = Vec::new();
    let (pair, stopping) = with_stand_ins(font, prepared, index, options, asked, &mut notes)?;
    if let Some(first) = stopping.into_iter().next() {
        return Err(first.error.into());
    }
    warnings.append(&mut notes);
    Ok(pair)
}

/// The glyphs that keep the static instance `target` of `font` from being made with `options`, in
/// glyph order, each with the differences found first. `font` is the source as
/// [`crate::sources_at`] takes it. None when nothing about a glyph stops it.
pub fn incompatible_at(font: &Font, target: &Target, options: &Options) -> Result<Vec<(String, Vec<Mismatch>)>, CompileError> {
    let Some(index) = crate::needs_instance_font(font, target) else { return Ok(Vec::new()) };
    let prepared = crate::prepare_source(font, &mut Vec::new());
    let own = match &prepared {
        std::borrow::Cow::Borrowed(_) => None,
        std::borrow::Cow::Owned(p) => Some(p),
    };
    let (_, stopping) = with_stand_ins(font, own, index, options, None, &mut Vec::new())?;
    let mut seen = HashSet::new();
    Ok(stopping
        .into_iter()
        .filter_map(|s| match s.error {
            InterpError::Incompatible { glyph, mismatches } if seen.insert(glyph.clone()) => Some((glyph, mismatches)),
            _ => None,
        })
        .collect())
}

/// The paths that go astray between the drawings the static instance `target` of `font` blends
/// ([`glyphcraft_interp::astray`]), of the glyphs its export with `options` draws, in glyph order.
/// `prepared` is what [`crate::prepare_source`] makes of `font`, or `font` itself: its paths are
/// looked at, with what is drawn into them. None for an instance that takes its glyphs from a
/// master as they are.
pub fn astray_at(font: &Font, prepared: &Font, target: &Target, options: &Options) -> Result<Vec<AstrayPath>, CompileError> {
    let Some(index) = crate::needs_instance_font(font, target) else { return Ok(Vec::new()) };
    let interpolation = glyphcraft_interp::instance::options_for(font, index)?;
    let mut found = glyphcraft_interp::instance::astray_paths(prepared, index, &interpolation)?;
    if !found.is_empty() {
        // Feature code reads widths, which no path changes.
        let options = Options { skip_features: true, ..options.clone() };
        let (source, _) = interpolated_source(font, index, &mut Vec::new())?;
        let drawn = match std::ptr::eq(font, prepared) {
            true => None,
            false => Some(interpolated_source(prepared, index, &mut Vec::new())?.0),
        };
        let needed = needed_glyphs(&source, drawn.as_ref(), index, &options, &[])?;
        found.retain(|x| needed.contains(&x.drawn_as));
    }
    Ok(found)
}

/// The instance fonts with stand-ins for the glyphs that cannot be interpolated, and the stand-ins
/// that would reach the exported font.
fn with_stand_ins(
    font: &Font,
    prepared: Option<&Font>,
    index: usize,
    options: &Options,
    asked: Option<&str>,
    notes: &mut Vec<String>,
) -> Result<(Pair, Vec<StandIn>), CompileError> {
    let passed = anchors_passed(font, options);
    let (mut source, mut stand_ins) = interpolated_source(passed.as_ref().unwrap_or(font), index, notes)?;
    let mut drawn = None;
    if let Some(p) = prepared {
        let (made, more) = interpolated_source(p, index, &mut Vec::new())?;
        stand_ins.extend(more);
        drawn = Some(made);
    }
    if stand_ins.is_empty() {
        return Ok(((source, drawn), stand_ins));
    }
    let order: HashMap<&str, usize> = font.glyphs.iter().enumerate().map(|(i, g)| (g.name.as_str(), i)).collect();
    stand_ins.sort_by_key(|s| order.get(s.glyph.as_str()).copied());

    // A query about the masters or the layers of a glyph (`mastersCompatible=0`) has its answer in
    // the font itself: the instance font has one layer of each glyph.
    let listed = listed(font, drawn.as_ref().unwrap_or(&source), index, options)?;
    let mut needed: Vec<String> = asked.map(str::to_string).into_iter().collect();
    needed.extend(stand_ins.iter().map(|s| &s.glyph).filter(|g| listed.contains(*g)).cloned());
    let mut reached = needed_glyphs(&source, drawn.as_ref(), index, options, &needed)?;
    let hidden: HashSet<String> = stand_ins.iter().map(|s| &s.glyph).filter(|g| reached.contains(*g) && !listed.contains(*g)).cloned().collect();
    if !hidden.is_empty() {
        crate::var::set_export(&mut source, &hidden, false);
        if let Some(drawn) = &mut drawn {
            crate::var::set_export(drawn, &hidden, false);
        }
        reached = needed_glyphs(&source, drawn.as_ref(), index, options, &needed)?;
    }
    stand_ins.retain(|s| reached.contains(&s.glyph));
    Ok(((source, drawn), stand_ins))
}

/// `font` with the anchors its smart and pinned components pass on written into the glyphs that use them, or `None` when it
/// has no such component. At the instance each glyph has one layer, and these components would pass on that one's anchors
/// while the outline is drawn from another.
fn anchors_passed(font: &Font, options: &Options) -> Option<Font> {
    let hosts: Vec<String> = font.glyphs.iter().filter(|g| needs_layers(font, g)).map(|g| g.name.clone()).collect();
    if hosts.is_empty() {
        return None;
    }
    let mut passed = font.clone();
    pass_part_anchors(font, crate::compile_glyph_data(options).as_deref(), &mut passed, &hosts);
    Some(passed)
}

/// The glyphs the instance font `at` exports once the lists are applied, their queries answered from
/// `font`, which holds every layer.
fn listed(font: &Font, at: &Font, index: usize, options: &Options) -> Result<HashSet<String>, CompileError> {
    let (names, edited) = export_params::exported_set(font, at.resolve(&Target::Instance(index))?, options)?;
    Ok(exported(&names, &edited).collect())
}

/// The code points two glyphs of a font file made from `resolved` share, with the names the glyphs have in `font`, its source:
/// what its compile refuses it for ([`CompileError::DuplicateCodepoint`]), with Export, Keep and Remove Glyphs applied.
pub fn shared_codes(font: &Font, resolved: Resolved, options: &Options) -> Result<Vec<SharedCode>, CompileError> {
    let (names, edited) = export_params::exported_set(font, resolved, options)?;
    let exported = names.iter().zip(&edited.glyphs).filter(|(_, g)| g.export);
    Ok(crate::preflight::shared_codes(exported.map(|(source, g)| (g.name.as_str(), source.as_str(), g.unicodes.as_slice()))))
}

/// The source names of the glyphs `edited` exports; `names` and `edited` as
/// [`export_params::exported_set`] gives them.
pub(crate) fn exported<'a>(names: &'a [String], edited: &'a Resolved) -> impl Iterator<Item = String> + 'a {
    names.iter().zip(&edited.glyphs).filter(|(_, g)| g.export).map(|(name, _)| name.clone())
}

/// The glyphs whose drawing the export of an instance font reads, by source name, those of `needed`
/// and their components among them. `source` and `drawn`: the instance font as stored and as
/// prepared (`None`: the same).
fn needed_glyphs(source: &Font, drawn: Option<&Font>, index: usize, options: &Options, needed: &[String]) -> Result<HashSet<String>, CompileError> {
    let drawn = drawn.unwrap_or(source);
    let resolved = drawn.resolve(&Target::Instance(index))?;
    let mut open = needed.to_vec();
    open.extend(token_glyphs(source, &resolved, options));
    let (names, edited) = export_params::exported_set(source, resolved, options)?;
    open.extend(exported(&names, &edited));
    Ok(reached(&names, &edited, open, |name, bases| {
        // The resolved glyph has the components of the master layer; the other layers hold colour.
        let layers = drawn.glyph(name).into_iter().flat_map(|g| &g.layers).filter(|l| !l.is_master_layer());
        bases.extend(layers.flat_map(|l| &l.shapes).filter_map(|s| match s {
            Shape::Component(c) => Some(c.glyph.clone()),
            _ => None,
        }));
    }))
}

/// The glyphs of `open` and everything drawn in them, at any depth, by source name. `names` and
/// `edited` as [`export_params::exported_set`] gives them; `bases` is handed each glyph with the
/// glyphs its components draw, and may change that list.
pub(crate) fn reached(names: &[String], edited: &Resolved, mut open: Vec<String>, bases: impl Fn(&str, &mut Vec<String>)) -> HashSet<String> {
    // The components name exported glyphs, which Rename Glyphs may have swapped.
    let by_name: HashMap<&str, usize> = names.iter().enumerate().map(|(i, name)| (name.as_str(), i)).collect();
    let by_exported: HashMap<&str, &str> = edited.glyphs.iter().zip(names).map(|(g, name)| (g.name.as_str(), name.as_str())).collect();
    let mut reached = HashSet::new();
    while let Some(name) = open.pop() {
        if reached.contains(&name) {
            continue;
        }
        let compiled = by_name.get(name.as_str()).and_then(|i| edited.glyphs.get(*i));
        let source_name = |base: &str| by_exported.get(base).map_or(base, |name| *name).to_string();
        let mut drawn: Vec<String> = compiled.into_iter().flat_map(|g| &g.components).map(|c| source_name(&c.base)).collect();
        bases(&name, &mut drawn);
        open.append(&mut drawn);
        reached.insert(name);
    }
    reached
}

/// The glyphs that tokens read: in the enabled feature code, with the instance's own parameters
/// applied, and in the names, parameters and feature labels of the export.
fn token_glyphs(source: &Font, resolved: &Resolved, options: &Options) -> Vec<String> {
    let mut found = Vec::new();
    let mut text = |text: &str| {
        if has_tokens(text) {
            found.extend(keys(text).into_iter().filter_map(|key| key.split_once(':')).map(|(glyph, _)| glyph.trim().to_string()));
        }
    };
    text(&resolved.family_name);
    text(&resolved.style_name);
    for p in &resolved.properties.0 {
        match &p.value {
            PropertyValue::Single(v) => text(v),
            PropertyValue::Localized(values) => values.iter().for_each(|l| text(&l.value)),
        }
    }
    for p in &resolved.params.0 {
        if let Value::String(v) = &p.value {
            text(v.as_str());
        }
    }
    if options.skip_features {
        return found;
    }
    // Parameters that cannot be applied are the layout stage's to report.
    let edited = glyphcraft_features::params::apply_instance_params(&source.features, &resolved.params).ok();
    let features = edited.as_ref().unwrap_or(&source.features);
    for label in features.features.iter().filter(|f| !f.disabled).flat_map(|f| &f.labels) {
        text(&label.value);
    }
    for entry in features.prefixes.iter().chain(&features.classes).chain(&features.features).filter(|e| !e.disabled) {
        let tokens = token_ranges(&entry.code).into_iter().filter_map(|range| entry.code.get(range));
        found.extend(tokens.filter_map(token_glyph).map(str::to_string));
    }
    found
}

/// The first glyph with a component of `name`: an exported one if there is any.
pub fn built_from<'a>(font: &'a Font, name: &str) -> Option<&'a str> {
    let uses = |g: &glyphcraft_model::Glyph| g.layers.iter().any(|l| l.shapes.iter().any(|s| matches!(s, Shape::Component(c) if c.glyph == name)));
    let mut users = font.glyphs.iter().filter(|g| uses(g)).peekable();
    let first = users.peek().map(|g| g.name.as_str());
    users.find(|g| g.export).map(|g| g.name.as_str()).or(first)
}

#[cfg(test)]
#[path = "left_out_tests.rs"]
mod tests;
