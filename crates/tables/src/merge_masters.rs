//! One variable font from the compiled masters of a designspace (P12.cli.16, .17): what
//! fontTools' `varLib.build` makes (MIT License, Copyright (c) 2017 Google Inc. and the fontTools
//! authors).
//!
//! The default master, the one at the default location, is copied and gets the variation tables:
//!
//! | Table | From |
//! |---|---|
//! | `fvar`, `avar`, `STAT`, `name` | the plan: axes, cross-axis mappings, named instances, style attributes; names take free ids |
//! | `gvar` | TrueType masters' points and phantom points ([`glyphs`]) |
//! | `CFF2` | CFF masters' charstrings and Private DICTs ([`cff`]), in place of `CFF `, with the glyph names in `post` |
//! | `HVAR`, `VVAR` | their advances |
//! | `MVAR` | their `OS/2`, `hhea`, `vhea` and `post` metrics |
//! | `cvar` | their control values, when their TrueType programs agree ([`hints`]) |
//! | `GPOS`, `GDEF` | their positioning values, anchors and ligature carets, when they differ ([`crate::interpolate_layout::variable`]) |
//! | `GSUB` feature variations | the plan's rules ([`rules`]) |
//!
//! A master that lacks a glyph or a table takes no part in it, so sparse masters work: each glyph
//! and each metric varies between the masters that have it. As fontTools reads them, a glyph
//! without an outline in a master, and an advance of 65,535, say that the master has no such
//! glyph or advance, and underline values of −32,768 that its `post` table is there for the names
//! only. Deltas are rounded half to even, one region at a time, as `varLib` rounds them.
//!
//! What differs from `varLib`:
//! - masters whose outlines do not match are refused, naming the glyphs; `varLib` leaves such a
//!   glyph out of `gvar`, so it stands still;
//! - `GSUB`, `BASE` and a version 1 `COLR` are not merged: they must be the same in every full
//!   master, and the default master's are kept. Every full master must have the `GDEF` and
//!   `GPOS` tables the default master has, and none it lacks. A sparse master (one without
//!   `OS/2`) may lack any of them;
//! - a vertical origin varies only where the default master has a `VORG` table;
//! - an outline whose advance is 65,535 moves with the advance the other masters give at that
//!   location, where `varLib` writes deltas towards 65,535 into `gvar`;
//! - `HVAR` is left out when no advance varies;
//! - the `GSUB` lookups `JSTF` names are followed when the rules' lookups go before them; `varLib` leaves the old indices,
//!   which then name other lookups.

use glyphcraft_compile::var::avar::{NormalizedMapping, build_avar_with};
use glyphcraft_compile::var::fvar::build_fvar;
use glyphcraft_compile::var::gvar::{GvarOptions, Models, build_gvar_with, region_deltas_with};
use glyphcraft_compile::var::hvar::{build_hvar, build_vvar};
use glyphcraft_compile::var::mvar::build_mvar;
use glyphcraft_compile::var::names::NameAllocator;
use glyphcraft_compile::var::stat::{StatInput, build_stat};
use glyphcraft_compile::var::{VarAxes, VarInstance, VarValue};
use write_fonts::types::{NameId, Tag as OtTag};

use crate::instance::static_tables::{set_weight_width_slant, u16_at};
use crate::interpolate_layout::variable;
use crate::layout_install;
use crate::sfnt::{SfntFont, Tag, tag_str};
use crate::{Result, TablesError};

mod cff;
mod glyphs;
mod hints;
mod rules;
#[cfg(test)]
mod tests;

pub use rules::RuleRecord;

/// The most masters one font is built from.
pub const MAX_MASTERS: usize = 256;
/// Most glyphs or masters a message names.
const MAX_NAMED: usize = 10;

const GSUB: Tag = *b"GSUB";
/// The tables compared between the masters: `GPOS` and `GDEF` are merged when they differ, the
/// others must be the same in every full master.
const SHARED_TABLES: [Tag; 5] = [*b"GDEF", *b"GPOS", GSUB, *b"BASE", *b"COLR"];
/// The tables a variable font cannot do without, with TrueType and with CFF outlines.
const REQUIRED_TRUETYPE: [Tag; 7] = [*b"head", *b"maxp", *b"hhea", *b"hmtx", *b"glyf", *b"loca", *b"fvar"];
const REQUIRED_CFF: [Tag; 6] = [*b"head", *b"maxp", *b"hhea", *b"hmtx", *b"CFF2", *b"fvar"];

/// One compiled master.
#[derive(Clone, Debug)]
pub struct Master {
    /// What messages call it.
    pub name: String,
    pub font: SfntFont,
    /// Its location, one normalized value per axis of the plan.
    pub location: Vec<f64>,
}

/// What the font gets besides the masters' own data.
#[derive(Clone, Copy, Debug)]
pub struct MergePlan<'a> {
    pub axes: &'a VarAxes,
    pub cross_axis: &'a [NormalizedMapping],
    pub instances: &'a [VarInstance],
    /// The `STAT` table to write; `None` keeps the default master's.
    pub stat: Option<&'a StatInput>,
    /// The designspace's substitution rules, overlaid.
    pub rules: &'a [RuleRecord],
    /// The features the rules go to: sorted, without repeats, at least one when there are rules.
    pub rule_features: &'a [OtTag],
    /// Leave out the `gvar` deltas interpolation between points gives.
    pub optimize_deltas: bool,
    /// Tables neither built nor kept.
    pub exclude: &'a [Tag],
}

/// A merged font, and what a user should know about it.
#[derive(Clone, Debug)]
pub struct Merged {
    pub font: SfntFont,
    pub warnings: Vec<String>,
}

fn bad(what: impl Into<String>) -> TablesError {
    TablesError::invalid(what)
}

fn compile_error(e: glyphcraft_compile::CompileError) -> TablesError {
    bad(e.to_string())
}

fn dump<T>(tag: Tag, table: &T) -> Result<Vec<u8>>
where
    T: write_fonts::FontWrite + write_fonts::validate::Validate,
{
    write_fonts::dump_table(table).map_err(|e| bad(format!("the '{}' table cannot be written: {e}", tag_str(tag))))
}

/// `names` with commas, the ones past [`MAX_NAMED`] as a count.
fn listed(names: &[String]) -> String {
    let shown = names.get(..MAX_NAMED.min(names.len())).unwrap_or_default().join(", ");
    match names.len().saturating_sub(MAX_NAMED) {
        0 => shown,
        more => format!("{shown} and {more} more"),
    }
}

/// The variable font of `masters` (see the module notes).
pub fn merge_masters(masters: &[Master], plan: &MergePlan<'_>) -> Result<Merged> {
    let default = check(masters, plan)?;
    // The default master first, as every model here lists it.
    let mut ordered: Vec<&Master> = vec![default];
    ordered.extend(masters.iter().filter(|m| !std::ptr::eq(*m, default)));
    let axis_count = u16::try_from(plan.axes.axes.len()).map_err(|_| bad("too many axes"))?;
    let skip = |tag: &Tag| plan.exclude.contains(tag);
    let differing = compare_tables(&ordered, plan.exclude)?;
    let is_cff = default.font.get(*b"glyf").is_none();

    let mut warnings = Vec::new();
    let mut out = default.font.clone();
    out.remove(*b"DSIG");
    let mut read = vec![glyphs::MasterGlyphs::read(default, None)?];
    for m in ordered.iter().skip(1) {
        let master = glyphs::MasterGlyphs::read(m, read.first())?;
        read.push(master);
    }
    let mut models = Models::default();
    let built = glyphs::sources(&ordered, &read, &mut models, &mut warnings)?;
    glyphs::clear_uneven_metrics_flags(&mut out, &read)?;
    let units = default.font.get(*b"head").and_then(|h| u16_at(h, 18)).unwrap_or(1000);
    if is_cff {
        cff::install(&mut out, &ordered, &read, &built.outlines, axis_count, units, &mut warnings)?;
    }
    if !is_cff && !skip(b"cvar") {
        hints::merge(&mut out, &ordered, &read, axis_count, &mut warnings)?;
    }
    if !is_cff && !skip(b"gvar") {
        let options = GvarOptions { optimize: plan.optimize_deltas };
        let gvar = build_gvar_with(axis_count, &built.outlines, &options, f64::round_ties_even).map_err(compile_error)?;
        out.insert(*b"gvar", dump(*b"gvar", &gvar)?);
    }
    if !skip(b"HVAR") && built.advances.iter().any(|a| !a.deltas.is_empty()) {
        out.insert(*b"HVAR", dump(*b"HVAR", &build_hvar(axis_count, &built.advances).map_err(compile_error)?)?);
    }
    if let Some(heights) = built.heights.as_ref().filter(|_| !skip(b"VVAR")) {
        let origins = if is_cff { cff::vertical_origins(&ordered, &read, &mut models)? } else { None };
        out.insert(*b"VVAR", dump(*b"VVAR", &build_vvar(axis_count, heights, origins.as_deref()).map_err(compile_error)?)?);
    }
    if !skip(b"MVAR")
        && let Some(mvar) = build_mvar(axis_count, &metric_values(&ordered, &mut models)?).map_err(compile_error)?
    {
        out.insert(*b"MVAR", dump(*b"MVAR", &mvar)?);
    }
    merge_layout(&mut out, &ordered, axis_count, differing)?;
    add_axis_tables(&mut out, plan)?;
    if !skip(&GSUB)
        && !plan.rules.is_empty()
        && let Some(glyphs) = read.first()
    {
        rules::add(&mut out, plan.rules, plan.rule_features, plan.axes, glyphs)?;
        layout_install::update_max_context(&mut out)?;
    }
    let defaults: Vec<(Tag, f64)> = plan.axes.axes.iter().map(|a| (a.tag.to_be_bytes(), a.default)).collect();
    set_weight_width_slant(&mut out, &defaults);
    for tag in plan.exclude {
        out.remove(*tag);
    }
    Ok(Merged { font: out, warnings })
}

/// Checks what can be checked before the glyphs are read; answers the default master.
fn check<'m>(masters: &'m [Master], plan: &MergePlan<'_>) -> Result<&'m Master> {
    if masters.len() < 2 {
        return Err(TablesError::BadOptions("a variable font needs at least two masters".into()));
    }
    if masters.len() > MAX_MASTERS {
        return Err(TablesError::TooLarge { what: "the number of masters", limit: MAX_MASTERS });
    }
    if !plan.rules.is_empty() && plan.rule_features.is_empty() {
        return Err(TablesError::BadOptions("substitution rules need a feature".into()));
    }
    for (i, m) in masters.iter().enumerate() {
        if m.location.len() != plan.axes.axes.len() || m.location.iter().any(|v| !(-1.0..=1.0).contains(v)) {
            return Err(TablesError::BadOptions(format!("master `{}` lies outside the axes", m.name)));
        }
        if let Some(other) = masters.iter().take(i).find(|o| o.location == m.location) {
            return Err(TablesError::BadOptions(format!("masters `{}` and `{}` are at the same location", other.name, m.name)));
        }
        if m.font.get(*b"fvar").is_some() {
            return Err(TablesError::BadOptions(format!("master `{}` is a variable font itself", m.name)));
        }
    }
    let default = masters
        .iter()
        .find(|m| m.location.iter().all(|v| *v == 0.0))
        .ok_or_else(|| TablesError::BadOptions("no master is at the default location of every axis".into()))?;
    let is_cff = default.font.get(*b"glyf").is_none() && default.font.get(*b"CFF ").is_some();
    let (own, other): (Tag, Tag) = if is_cff { (*b"CFF ", *b"glyf") } else { (*b"glyf", *b"CFF ") };
    for m in masters {
        if m.font.get(own).is_some() {
            continue;
        }
        if m.font.get(other).is_some() {
            return Err(TablesError::BadOptions(format!("master `{}` mixes TrueType and CFF outlines with the default master", m.name)));
        }
        if m.font.get(*b"CFF2").is_some() {
            return Err(TablesError::Unsupported(format!("a variable font from CFF2 masters (master `{}`)", m.name)));
        }
        return Err(bad(format!("master `{}` has no '{}' table", m.name, tag_str(own))));
    }
    let required: &[Tag] = if is_cff { &REQUIRED_CFF } else { &REQUIRED_TRUETYPE };
    if let Some(tag) = plan.exclude.iter().find(|t| required.contains(t)) {
        return Err(TablesError::BadOptions(format!("this variable font needs its '{}' table", tag_str(*tag))));
    }
    let units = |m: &Master| m.font.get(*b"head").and_then(|h| u16_at(h, 18));
    if let Some(other) = masters.iter().find(|m| units(m) != units(default)) {
        return Err(TablesError::BadOptions(format!("master `{}` has other units per em than the default master `{}`", other.name, default.name)));
    }
    Ok(default)
}

/// Which of the [`SHARED_TABLES`] of the masters (the default first) are to be merged, refusing
/// those that differ and cannot be.
fn compare_tables(masters: &[&Master], exclude: &[Tag]) -> Result<variable::Which> {
    let mut which = variable::Which { gpos: false, gdef: false, gdef_excluded: exclude.contains(b"GDEF") };
    let Some((default, others)) = masters.split_first() else { return Ok(which) };
    let own_order = crate::ttx::glyph_order(&default.font)?;
    for tag in SHARED_TABLES.into_iter().filter(|t| !exclude.contains(t)) {
        // A version 0 COLR has nothing that varies; its layers are the default master's.
        let still = |font: &SfntFont| tag == *b"COLR" && font.get(tag).is_none_or(|t| u16_at(t, 0) == Some(0));
        if still(&default.font) && others.iter().all(|m| still(&m.font)) {
            continue;
        }
        let mut own_text: Option<String> = None;
        for m in others {
            let same = match (default.font.get(tag), m.font.get(tag)) {
                (None, None) => true,
                (Some(_), None) => m.font.get(*b"OS/2").is_none(),
                (None, Some(_)) => false,
                (Some(a), Some(b)) if a == b && crate::ttx::glyph_order(&m.font)? == own_order => true,
                // Other bytes, or other glyph ids, can still say the same by glyph name.
                (Some(_), Some(_)) => {
                    let text = |font: &SfntFont| {
                        crate::ttx::dump(font, &crate::ttx::DumpOptions { tables: vec![tag], no_version: true, ..Default::default() })
                    };
                    let own = match own_text.take() {
                        Some(t) => t,
                        None => text(&default.font)?,
                    };
                    let same = own == text(&m.font)?;
                    own_text = Some(own);
                    same
                }
            };
            // Where both have the table, positioning and `GDEF` are merged.
            let both = default.font.get(tag).is_some() && m.font.get(tag).is_some();
            if !same && both && tag == *b"GPOS" {
                which.gpos = true;
            } else if !same && both && tag == *b"GDEF" {
                which.gdef = true;
            } else if !same {
                return Err(TablesError::Unsupported(format!(
                    "merging '{0}' tables that differ (master `{1}` and the default master `{2}`); leaving '{0}' out builds the font without it",
                    tag_str(tag),
                    m.name,
                    default.name
                )));
            }
        }
    }
    Ok(which)
}

/// Puts the variable `GPOS` and `GDEF` of the masters (the default first) into `out`.
fn merge_layout(out: &mut SfntFont, masters: &[&Master], axis_count: u16, which: variable::Which) -> Result<()> {
    if !which.gpos && !which.gdef {
        return Ok(());
    }
    let layouts: Vec<variable::Layout<'_>> = masters.iter().map(|m| variable::Layout { font: &m.font, location: &m.location }).collect();
    let merged = variable::merge(&layouts, axis_count, which).map_err(|(tag, e)| match e {
        TablesError::Invalid(what) => {
            let having: Vec<String> =
                masters.iter().filter(|m| m.font.get(tag).is_some()).enumerate().map(|(i, m)| format!("{i} is `{}`", m.name)).collect();
            TablesError::Unsupported(format!(
                "merging the masters' '{0}' tables: {what} (master {1}); leaving '{0}' out builds the font without it",
                tag_str(tag),
                listed(&having)
            ))
        }
        other => other,
    })?;
    if let Some(gpos) = merged.gpos {
        out.insert(*b"GPOS", gpos);
    }
    if let Some(gdef) = merged.gdef {
        out.insert(*b"GDEF", gdef);
    }
    Ok(())
}

/// Writes `fvar`, `avar`, `STAT` (when the plan has one) and the names they use.
fn add_axis_tables(out: &mut SfntFont, plan: &MergePlan<'_>) -> Result<()> {
    let own = layout_install::english_names(out)?;
    let first = layout_install::first_free_name_id(out)?;
    let mut names = NameAllocator::with_static(own.into_iter().map(|(id, text)| (NameId::new(id), text))).starting_at(first);
    let fvar = build_fvar(plan.axes, plan.instances, &mut names).map_err(compile_error)?;
    out.insert(*b"fvar", dump(*b"fvar", &fvar)?);
    if !plan.exclude.contains(b"avar")
        && let Some(avar) = build_avar_with(plan.axes, plan.cross_axis).map_err(compile_error)?
    {
        out.insert(*b"avar", dump(*b"avar", &avar)?);
    }
    if let Some(input) = plan.stat.filter(|_| !plan.exclude.contains(b"STAT")) {
        let stat = build_stat(input, &mut names).map_err(compile_error)?;
        out.insert(*b"STAT", dump(*b"STAT", &stat)?);
    }
    let added: Vec<(u16, String)> = names.records().iter().map(|(id, text)| (id.to_u16(), text.clone())).collect();
    let mut table = layout_install::add_english_names(out.get(*b"name"), &added)?;
    let translated: Vec<(u16, u16, String)> = names.localized().iter().map(|(id, language, text)| (id.to_u16(), *language, text.clone())).collect();
    if !translated.is_empty() {
        table = layout_install::add_translated_names(&table, &translated)?;
    }
    out.insert(*b"name", table);
    Ok(())
}

/// A value at each of `locations` (the default first) as its default and rounded deltas.
fn value(models: &mut Models, locations: &[Vec<f64>], values: &[f64], what: impl Fn() -> String) -> Result<VarValue> {
    let default = values.first().copied().unwrap_or(0.0) as i32;
    if locations.len() < 2 {
        return Ok(VarValue { default, deltas: Vec::new() });
    }
    let model = models.get(locations).map_err(|e| bad(format!("{}: {e}", what())))?;
    let rows: Vec<Vec<f64>> = values.iter().map(|v| vec![*v]).collect();
    let mut deltas = Vec::new();
    for (region, d) in region_deltas_with(model, &rows, f64::round_ties_even).map_err(|e| bad(format!("{}: {e}", what())))? {
        let d = d.first().copied().unwrap_or(0.0);
        if !(f64::from(i16::MIN)..=f64::from(i16::MAX)).contains(&d) {
            return Err(bad(format!("{}: a delta of {d} units does not fit the table", what())));
        }
        if d != 0.0 {
            deltas.push((region, d as i32));
        }
    }
    Ok(VarValue { default, deltas })
}

/// The `MVAR` value tags: the table each reads, the field's offset, and whether it is unsigned.
const METRICS: [(&[u8; 4], Tag, usize, bool); 28] = [
    (b"cpht", *b"OS/2", 88, false),
    (b"hasc", *b"OS/2", 68, false),
    (b"hcla", *b"OS/2", 74, true),
    (b"hcld", *b"OS/2", 76, true),
    (b"hcof", *b"hhea", 22, false),
    (b"hcrn", *b"hhea", 20, false),
    (b"hcrs", *b"hhea", 18, false),
    (b"hdsc", *b"OS/2", 70, false),
    (b"hlgp", *b"OS/2", 72, false),
    (b"sbxo", *b"OS/2", 14, false),
    (b"sbxs", *b"OS/2", 10, false),
    (b"sbyo", *b"OS/2", 16, false),
    (b"sbys", *b"OS/2", 12, false),
    (b"spxo", *b"OS/2", 22, false),
    (b"spxs", *b"OS/2", 18, false),
    (b"spyo", *b"OS/2", 24, false),
    (b"spys", *b"OS/2", 20, false),
    (b"stro", *b"OS/2", 28, false),
    (b"strs", *b"OS/2", 26, false),
    (b"undo", *b"post", 8, false),
    (b"unds", *b"post", 10, false),
    (b"vasc", *b"vhea", 4, false),
    (b"vcof", *b"vhea", 22, false),
    (b"vcrn", *b"vhea", 20, false),
    (b"vcrs", *b"vhea", 18, false),
    (b"vdsc", *b"vhea", 6, false),
    (b"vlgp", *b"vhea", 8, false),
    (b"xhgt", *b"OS/2", 86, false),
];

/// The metrics `MVAR` varies, each between the masters (the default first) that state it.
fn metric_values(masters: &[&Master], models: &mut Models) -> Result<Vec<(OtTag, VarValue)>> {
    let mut out = Vec::new();
    for (tag, table, at, unsigned) in METRICS {
        let read = |m: &Master| -> Option<f64> {
            let raw = u16_at(m.font.get(table)?, at)?;
            if table == *b"post" && raw == 0x8000 {
                return None;
            }
            Some(if unsigned { f64::from(raw) } else { f64::from(raw as i16) })
        };
        if masters.first().is_none_or(|m| read(m).is_none()) {
            continue;
        }
        let (locations, values): (Vec<Vec<f64>>, Vec<f64>) = masters.iter().filter_map(|m| Some((m.location.clone(), read(m)?))).unzip();
        out.push((OtTag::new(tag), value(models, &locations, &values, || format!("the metric `{}`", String::from_utf8_lossy(tag)))?));
    }
    Ok(out)
}
