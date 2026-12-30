//! The engine's export stage (`docs/plans/M7.md` § 3 › Export-time parameters): the export-time
//! parameters that need the engine, run on a copy of the font before the compiler resolves it. In
//! order:
//!
//! 1. linked sources: Import Font and Import Master refreshed from their files ([`crate::linked`]),
//!    once per export ([`linked`]);
//! 2. PreFilter strings on the target master's layers, components still in place (in an
//!    interpolated instance the corner, cap, segment, smart and pinned components and the brushes
//!    are drawn already);
//! 3. Scale to UPM, through `glyphcraft_fontinfo::scale`;
//! 4. Filter strings, after every composite of the target master's layers is decomposed.
//!
//! The steps of a static instance that the compiler interpolates run after interpolating, on the
//! font of one master made at the instance ([`job_fonts`]). The master whose parameters count is
//! the one the instance sits at, else the interpolated one.
//!
//! A variable font's steps run in [`prepare_variable`] instead, in the same order: the filters of
//! its variable font setting on every master and on the intermediate and alternate layers too,
//! since a variable font keeps those layers as sources. Filters of the font and its masters are
//! reported and not run.
//!
//! Every job built here is a static font, so PreFilter always runs. Filter and PreFilter strings
//! come from the font, the master and the instance, in that order, and all of them run; at most
//! [`glyphcraft_fontinfo::MAX_FILTER_STRINGS`] of both together. Scale to UPM is one value: the
//! instance's, else the master's, else the font's (of a variable font: the setting's, else the
//! font's). Each string that names a built-in filter runs
//! through `filter.apply` in a session of its own that holds the copy, so export and the Filter
//! menu share one implementation per filter. Locked glyphs, paths, components and anchors are unlocked in that copy
//! first: a lock guards editing, not export.
//!
//! A string whose name is no built-in filter names an installed filter module, by id or by name
//! (`glyphcraft_plugins::export_filter`). The module runs on the target master's layer of every
//! glyph that `include:` and `exclude:` let through, through the same
//! `glyphcraft_plugins::export_filter::run_on_layer` as `plugin.runFilter`, and all its layers
//! change in one edit. A name that is neither a built-in filter nor an installed module, or a
//! module that is turned off or not loaded (safe mode), refuses the export with a message naming
//! it: the font would come out without a filter its source asks for. Parameters the module cannot
//! take, and a module that fails on a glyph, are warnings, and that string changes nothing. The
//! session's modules reach this stage through [`ModuleScope`](crate::extensions::ModuleScope), which `Session::execute` enters
//! for each command, also for each step of a command that runs others.
//!
//! Before Filter decomposes, each glyph with a component in the target master, a smart one
//! included, is given the anchors it would have inherited from its components, so mark attachment survives the decomposition (not for
//! UFO-family sources, whose propagation follows their own filter list).
//!
//! `Autohinting`, the app function the handbook lists among the filter strings, is not a filter
//! of the Filter menu and changes no outline: a Filter or PreFilter string that names it, at any
//! level, turns autohinting on for an instance's export as the instance's Autohint parameter
//! would, whatever that parameter or the export option says, and so applies to the outlines
//! every other filter string leaves ([`AUTOHINTING`]). On a variable font setting it turns on the
//! setting's Autohint. A master has no Autohint parameter, so a master's export reports the string
//! as not used.
//!
//! Save as TrueType and Webfont Formats, both instance parameters, choose the outline format and
//! the containers of their instance's files whatever the export asked for ([`instance_outputs`]);
//! the fonts of a collection keep its format.
//!
//! A parameter that cannot be used is reported as a warning and skipped; a Scale to UPM that
//! cannot be applied refuses the export, since the font would come out at the wrong size. Export
//! Folder ([`export_folder`], of a variable font [`setting_folder`]) names the sub-folder of the
//! destination the font's files go to.
//! The compiler's stage (glyph sets, names, the `kern` table) runs after resolving, in
//! `glyphcraft_compile::export_params`.
//!
//! File › Export, `font.compile`, the CLI, the control channel and the oracle harness all build
//! through `cmd::compile::build`, which calls [`linked`] once and [`job_fonts`] for every job;
//! `font.compilePlan` calls the same two. What shows or checks an exported font without writing one
//! compiles it with [`compile_exported`].
//!
//! Rows: `Filter`, `PreFilter`, the `filter.customParameter.*` rows (`.autohinting`: M10.31),
//! `export.instanceExportFolder` (M7.10); `Import Font`, `Import Master` (M7.12); `Scale to UPM`
//! (M7.4 scales, M7.10 runs it); `filter.customParameter.thirdParty`,
//! `filter.menu.pluginFiltersListed` (M13.4, module filters); `Save as TrueType`, `Webfont
//! Formats`, `DisableAllAutomaticBehaviour` (M2.10).

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use glyphcraft_color::ColorLayerKind;
use glyphcraft_compile::export_params::DISABLE_AUTOMATIC;
use glyphcraft_compile::thickness::outline_of_pen;
use glyphcraft_compile::{CompileError, Compiled, Flavour, Options};
use glyphcraft_geom::{Affine, Point};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::plist::{Num, Number, Value as PValue};
use glyphcraft_model::stroke_scale::{place_stroke, turn_stroked};
use glyphcraft_model::{
    Anchor, Font, Glyph, Layer, MAX_COMPONENT_DEPTH, MAX_OUTLINE_ELEMENTS, Master, Params, Resolved, Shape, ShapeAttrs, Target, Transform, param_flag,
};
use glyphcraft_plugins::Plugin;
use glyphcraft_plugins::export_filter::{self as module_filter, FilterCall};
use serde_json::{Map, Value};

use crate::cmd::compile::{Container, Job};
use crate::cmd::filter::{Alike, Places, alike, corners_alike, covered_alike, run_filter_string, run_offset_compatible, run_round_compatible};
use crate::extensions::{ModuleEntry, ModuleScope, ModuleSet};
use crate::{EngineError, Result};

const FILTER: &str = "Filter";
const PRE_FILTER: &str = "PreFilter";
const SCALE_TO_UPM: &str = "Scale to UPM";
const EXPORT_FOLDER: &str = "Export Folder";
const SAVE_AS_TRUETYPE: &str = "Save as TrueType";
const WEBFONT_FORMATS: &str = "Webfont Formats";
/// The filter string of the app function that runs the autohinter (`filter.customParameter.autohinting`).
const AUTOHINTING: &str = "Autohinting";
/// The instance parameter Autohinting turns on (`glyphcraft_hinting::settings::AUTOHINT`).
const AUTOHINT: &str = "Autohint";

/// Most nodes and components decomposition for Filter may write for one job, over all glyphs.
/// Each layer has [`MAX_OUTLINE_ELEMENTS`] of its own; glyphs past this keep their components.
const MAX_DECOMPOSED_ELEMENTS: usize = 20_000_000;

/// Most intermediate and alternate layers of one glyph under one master that the filters of a
/// variable export reach; each takes a pass over the font. Layers past it are exported unfiltered,
/// with a warning.
const MAX_SPECIAL_LAYER_PASSES: usize = 64;
/// Most parts of a glyph's color layers that the filter strings change ([`filter_color_layers`]).
const MAX_COLOR_PASSES: usize = 256;

/// Most glyphs a warning names.
const MAX_NAMED_GLYPHS: usize = 20;

/// Where two design locations count as the same (as the model's resolution).
const SAME_LOCATION: f64 = 1e-9;

/// What the steps may read besides the font.
pub struct StepContext<'a> {
    /// The document's glyph database (filters that look up glyph data, decomposition).
    pub data: &'a Arc<GlyphData>,
}

/// `font` with its linked sources read from their files, once for a whole export: every job
/// shares the result. `path` is the document's file, which relative paths start from; `None` for
/// a document never saved.
pub fn linked<'f>(font: &'f Font, path: Option<&Path>, data: &GlyphData, warnings: &mut Vec<String>) -> Result<Cow<'f, Font>> {
    Ok(match crate::linked::resolve(font, path, data, warnings)? {
        Some(linked) => Cow::Owned(linked),
        None => Cow::Borrowed(font),
    })
}

/// The fonts one job is built from.
pub struct JobFonts<'f> {
    /// The font as stored, which gives the kerning, the features and the anchors.
    pub source: Cow<'f, Font>,
    /// [`Self::source`] with its corners, caps, smart components and the like drawn
    /// (`glyphcraft_compile::prepare_source`), which gives the outlines.
    pub drawn: Cow<'f, Font>,
}

/// The fonts `job` is built from, with its steps run. `font` is the whole font (already
/// [`linked`]), and `prepared` what `glyphcraft_compile::prepare_source` makes of it: `font` itself
/// when it has nothing to draw.
///
/// A static instance the compiler interpolates (`glyphcraft_compile::needs_instance_font`: one
/// away from the masters, for example) is interpolated first, and its steps run on that font of
/// one master: the parameters of the font, of the master and of the instance apply. The master is
/// the one the instance sits at, as for an instance the compiler does not interpolate; away from
/// the masters it is the interpolated one (the origin master, its numbers interpolated). Without a
/// step it is the font the compiler makes, unchanged. At a master, a glyph without a layer for it is drawn first
/// (`glyphcraft_compile::not_drawn`).
///
/// The inner error is one of interpolating the instance.
pub fn job_fonts<'f>(
    font: &'f Font,
    prepared: &'f Font,
    job: &Job,
    options: &Options,
    ctx: &StepContext,
    warnings: &mut Vec<String>,
) -> Result<std::result::Result<JobFonts<'f>, CompileError>> {
    if glyphcraft_compile::needs_instance_font(font, &job.target).is_some() {
        let (source, drawn) = match glyphcraft_compile::sources_at(font, &job.target, options, warnings) {
            Ok(pair) => pair,
            Err(e) => return Ok(Err(e)),
        };
        // Smart components can only be drawn in the masters, whose layers they interpolate, so
        // the steps read the drawing made there. A font without anything to draw is one font.
        let own = (!std::ptr::eq(prepared, font)).then_some(&*drawn);
        let at = target_master(font, &job.target).and_then(|id| master_params(font, &id));
        let stepped = run_steps(&source, own, at, job, ctx, warnings)?.map(|Stepped { source, drawn }| {
            let drawn = drawn.unwrap_or_else(|| source.clone());
            JobFonts { source: Cow::Owned(source), drawn: Cow::Owned(drawn) }
        });
        return Ok(Ok(stepped.unwrap_or(JobFonts { source, drawn })));
    }
    let filled = match glyphcraft_compile::not_drawn::with_missing_drawn(font, &job.target, options, warnings) {
        Ok(filled) => filled,
        Err(e) => return Ok(Err(e)),
    };
    Ok(Ok(match run_steps(filled.as_ref().unwrap_or(font), None, None, job, ctx, warnings)? {
        Some(Stepped { source, .. }) => {
            let drawn = glyphcraft_compile::prepare_source(&source, warnings).into_owned();
            JobFonts { source: Cow::Owned(source), drawn: Cow::Owned(drawn) }
        }
        None => match filled {
            Some(source) => {
                let drawn = glyphcraft_compile::prepare_source(&source, warnings).into_owned();
                JobFonts { source: Cow::Owned(source), drawn: Cow::Owned(drawn) }
            }
            None => JobFonts { source: Cow::Borrowed(font), drawn: Cow::Borrowed(prepared) },
        },
    }))
}

/// The font the export writes for `job` in `flavour`, made in memory from the document `font`: for
/// what shows or checks an exported font without writing one (the audit's binary checks, a
/// document's proof, `textPreview.render`). The document's linked sources are taken as they were last
/// read, and an external autohinter is not run. A filter module a Filter string names is looked
/// for in the [`ModuleScope`] in force.
pub fn compile_exported(font: &Font, job: &Job, flavour: Flavour, options: &Options, data: &Arc<GlyphData>) -> Result<Compiled> {
    font.check()?;
    let mut warnings = Vec::new();
    let plain = glyphcraft_model::alternates::in_plain_form(font);
    let filtered = glyphcraft_compile::source_filters::apply(plain.as_ref().unwrap_or(font), &mut warnings)?;
    let font: &Font = &filtered;
    let prepared = glyphcraft_compile::prepare_source(font, &mut warnings);
    let JobFonts { source, drawn } = job_fonts(font, &prepared, job, options, &StepContext { data }, &mut warnings)??;
    let resolved = glyphcraft_compile::drawing::resolve(&drawn, &job.target)?;
    let options = glyphcraft_compile::with_instance_feature_axes(options, font, &job.target);
    let mut compiled = glyphcraft_compile::compile_resolved_from(&source, resolved, flavour, &options)?;
    warnings.append(&mut compiled.warnings);
    compiled.warnings = warnings;
    Ok(compiled)
}

/// A font the steps changed.
pub struct Stepped {
    pub source: Font,
    /// The drawing, when it is a font of its own.
    drawn: Option<Font>,
}

/// `font` with the steps of `job` run on the master its target sits at; `None` when none applies.
/// `drawn` is the drawing of `font` when the caller has made one, and gets the same steps.
/// `at` is the parameter list that counts for the master, when it is not that master's own.
/// Warnings name the parameters that could not be used and what a step could not do in the
/// drawing: that of `drawn`, which is exported, and of `font` only without one.
pub fn run_steps(
    font: &Font,
    drawn: Option<&Font>,
    at: Option<&Params>,
    job: &Job,
    ctx: &StepContext,
    warnings: &mut Vec<String>,
) -> Result<Option<Stepped>> {
    // A target without a master is left to the compiler to report.
    let Some(master) = target_master(font, &job.target) else { return Ok(None) };
    let (pre, post, upm, autohinting) = {
        let levels = levels(font, at.or_else(|| master_params(font, &master)), &job.target);
        let autohinting = autohinting_asked(&levels, warnings);
        let mut pre = filter_strings(&levels, PRE_FILTER, warnings);
        let mut post = filter_strings(&levels, FILTER, warnings);
        let total = pre.len().saturating_add(post.len());
        if total > glyphcraft_fontinfo::MAX_FILTER_STRINGS {
            pre.truncate(glyphcraft_fontinfo::MAX_FILTER_STRINGS);
            post.truncate(glyphcraft_fontinfo::MAX_FILTER_STRINGS.saturating_sub(pre.len()));
            warnings.push(format!(
                "{} has {total} Filter and PreFilter parameters; only the first {} were run",
                job.label,
                glyphcraft_fontinfo::MAX_FILTER_STRINGS
            ));
        }
        (usable(pre, warnings)?, usable(post, warnings)?, scale_target(&levels, warnings), autohinting)
    };
    let upm = upm.filter(|u| *u != font.units_per_em);
    if !autohinting && pre.is_empty() && upm.is_none() && post.is_empty() {
        return Ok(None);
    }
    let mut source = font.clone();
    let mut drawn = drawn.cloned();
    if autohinting {
        source = autohint_on(source, job, warnings);
        // It has reported why it could not.
        drawn = drawn.map(|d| autohint_on(d, job, &mut Vec::new()));
    }
    if !pre.is_empty() {
        match drawn.take() {
            Some(d) => {
                let colors = color_shapes(&source, &master, warnings);
                source = run_filters(source, &master, &pre, None, &mut Vec::new())?;
                source = filter_color_layers(source, &master, colors, &pre, warnings)?;
                let colors = color_shapes(&d, &master, &mut Vec::new());
                let filtered = run_filters(d, &master, &pre, None, warnings)?;
                drawn = Some(filter_color_layers(filtered, &master, colors, &pre, &mut Vec::new())?);
            }
            None => {
                let colors = color_shapes(&source, &master, warnings);
                source = run_filters(source, &master, &pre, None, warnings)?;
                source = filter_color_layers(source, &master, colors, &pre, warnings)?;
            }
        }
    }
    if let Some(upm) = upm {
        match drawn.take() {
            Some(d) => {
                source = scaled(&source, upm, &job.label, &mut Vec::new())?;
                drawn = Some(scaled(&d, upm, &job.label, warnings)?);
            }
            None => source = scaled(&source, upm, &job.label, warnings)?,
        }
    }
    if !post.is_empty() {
        // The levels override each other as resolving merges them: the instance's value, else the
        // master's, else the font's.
        let disabled = levels(&source, at.or_else(|| master_params(&source, &master)), &job.target)
            .into_iter()
            .rev()
            .flatten()
            .find_map(|p| p.get(DISABLE_AUTOMATIC).and_then(param_flag))
            .unwrap_or(false);
        // Before the composites are drawn, which copy their bases' outlines and not their anchors.
        bake_origin(&mut source, &master);
        if let Some(d) = &mut drawn {
            bake_origin(d, &master);
        }
        let inherited = if disabled { Inherited::new() } else { inherited_anchors(&source, &master, ctx.data, warnings) };
        let decomposed = decompose_master(&source, drawn, &master, &inherited, warnings);
        let colors = color_shapes(&decomposed, &master, warnings);
        source = run_filters(decomposed, &master, &post, None, warnings)?;
        source = filter_color_layers(source, &master, colors, &post, warnings)?;
        // Nothing is left to draw in it.
        drawn = None;
    }
    Ok(Some(Stepped { source, drawn }))
}

/// `font`, which `label` is built from, scaled to `upm` units per em. A scaling that cannot be done
/// is an error.
fn scaled(font: &Font, upm: u16, label: &str, warnings: &mut Vec<String>) -> Result<Font> {
    let (mut scaled, notes) = glyphcraft_fontinfo::scale::scale_font_reporting(font, upm).map_err(|e| EngineError::BadParams {
        command: SCALE_TO_UPM.into(),
        message: format!("{label} cannot be scaled to {upm} units per em: {e}"),
    })?;
    warnings.extend(notes.into_iter().map(|w| format!("{label}: {w}")));
    glyphcraft_fontinfo::scale::keep_underline(&mut scaled, font.units_per_em);
    Ok(scaled)
}

/// The font the variable font of `setting` is built from: `font` with the setting's PreFilter and
/// Filter parameters, then `extra` (filter strings), run on every master and on every
/// intermediate and alternate layer that draws an outline
/// (`variableFontSetting.wholeFontParameters`), so a filter that changes the point structure
/// changes every source of a glyph alike. Every PreFilter runs before any Filter, and between the
/// two the whole font is scaled to the setting's Scale to UPM, else the font's; before Filter,
/// the components of the special layers are drawn as outlines, as the masters' are
/// ([`decompose_special_layers`]). A glyph whose sources Offset Curve or Round Corners leaves incompatible
/// takes the outlines it gets with Keep Compatible (`filter.offsetCurve.keepCompatible`) or Compatible
/// Outlines (`filter.roundCorners.compatible`) instead, with a warning. The compile refuses outlines the filters otherwise leave incompatible.
/// `font` may already hold the strings of `extra` as Filter parameters of its own
/// (`font.compile` adds them for its static fonts).
pub fn prepare_variable<'f>(
    font: &'f Font,
    setting: Option<usize>,
    extra: &[String],
    ctx: &StepContext,
    warnings: &mut Vec<String>,
) -> Result<Cow<'f, Font>> {
    let instance = setting.and_then(|i| font.instances.get(i));
    let own = instance.map(|inst| &inst.params);
    let levels = [None, None, own];
    let mut notes = Vec::new();
    if has_other_filters(font, extra) {
        notes.push(format!(
            "the {FILTER} and {PRE_FILTER} parameters of the font and its masters were not run: a variable font runs those of its variable font setting"
        ));
    }
    let upm = scale_target(&[Some(&font.info.params), None, own], &mut notes);
    if let Some(master) = font.masters.iter().find(|m| m.params.get(SCALE_TO_UPM).is_some()) {
        notes.push(format!(
            "the {SCALE_TO_UPM} parameter of the master {} was not used: a variable font has one size, which its variable font setting or the font gives",
            font.master_label(master)
        ));
    }
    let autohinting = autohinting_asked(&levels, &mut notes) || extra.iter().any(|text| autohinting_name(text));
    let pre = filter_strings(&levels, PRE_FILTER, &mut notes);
    let mut post = filter_strings(&levels, FILTER, &mut notes);
    post.extend(extra.iter().filter(|text| !autohinting_name(text)).map(|text| (FILTER, text.clone())));
    if pre.len().saturating_add(post.len()) > glyphcraft_fontinfo::MAX_FILTER_STRINGS {
        return Err(EngineError::Unsupported(format!("more than {} filters for one variable font", glyphcraft_fontinfo::MAX_FILTER_STRINGS)));
    }
    let (pre, post) = (usable(pre, &mut notes)?, usable(post, &mut notes)?);
    let mut out = Cow::Borrowed(font);
    if autohinting {
        match setting.filter(|_| instance.is_some()) {
            Some(i) => out = Cow::Owned(with_autohint(out.into_owned(), i)),
            None => notes.push(format!(
                "the {AUTOHINTING} filter string was not used: it turns on the {AUTOHINT} parameter of a variable font setting, and the font has none"
            )),
        }
    }
    let specials: Vec<(String, SpecialLayers)> = if pre.is_empty() && post.is_empty() {
        Vec::new()
    } else {
        if let Some(first) = font.glyphs.iter().find(|g| font.masters.iter().any(|m| color_layers(g, &m.id).next().is_some())) {
            notes.push(format!(
                "the {FILTER} and {PRE_FILTER} parameters do not change color layers in a variable font: the colored drawing of `{}` and of other glyphs with color layers stays as it is",
                first.name
            ));
        }
        font.masters.iter().map(|m| (m.id.clone(), special_layers(font, &m.id))).collect()
    };
    let steps = VariableSteps {
        specials: &specials,
        upm,
        label: instance.map(|inst| inst.name.as_str()).filter(|name| !name.is_empty()).unwrap_or("the variable font"),
        propagates: ![own, Some(&font.info.params)]
            .into_iter()
            .flatten()
            .find_map(|p| p.get(DISABLE_AUTOMATIC).and_then(param_flag))
            .unwrap_or(false),
        data: ctx.data,
        alike: &[],
    };
    let which: Vec<Alike> = pre.iter().chain(&post).filter_map(FilterStep::alike).collect();
    let before = (!which.is_empty()).then(|| out.clone());
    out = steps.run(out, &pre, &post, &mut notes)?;
    if let Some(before) = before {
        let broken = incompatible_glyph_names(&out, setting);
        if !broken.is_empty() {
            let (pre, post) = (keeping_compatible(pre), keeping_compatible(post));
            // It reports what the first run has reported.
            let again = VariableSteps { alike: &broken, ..steps }.run(before, &pre, &post, &mut Vec::new())?;
            out = Cow::Owned(take_compatible(out.into_owned(), &again, setting, (broken, &which), &mut notes));
        }
    }
    // Every master says the same of a filter that could not be used.
    for note in notes {
        if !warnings.contains(&note) {
            warnings.push(note);
        }
    }
    Ok(out)
}

/// What the filter steps of a variable font need besides the font and the strings.
struct VariableSteps<'a> {
    specials: &'a [(String, SpecialLayers)],
    upm: Option<u16>,
    /// What the font is called in messages.
    label: &'a str,
    /// Composites keep the anchors they inherit.
    propagates: bool,
    data: &'a GlyphData,
    /// The glyphs whose sources Round Corners keeps alike.
    alike: &'a [String],
}

impl VariableSteps<'_> {
    /// `out` with `pre` run, then scaled, then `post` run, on every source.
    fn run<'f>(&self, mut out: Cow<'f, Font>, pre: &[FilterStep], post: &[FilterStep], notes: &mut Vec<String>) -> Result<Cow<'f, Font>> {
        let specials = self.specials;
        if !pre.is_empty() {
            out = self.run_on_sources(out, pre, None, notes)?;
        }
        if let Some(upm) = self.upm.filter(|u| *u != out.units_per_em) {
            crate::work::check()?;
            out = Cow::Owned(scaled(&out, upm, self.label, notes)?);
        }
        if !post.is_empty() {
            // Every source at once: a special layer's components draw the special layers of their bases too.
            let mut placed = out.into_owned();
            bake_origin_where(&mut placed, |l| l.is_master_layer() || is_special(l));
            out = Cow::Owned(placed);
            let drawn = decompose_special_layers(&out, specials, notes);
            // Decomposing the first master draws the smart components of every master, which then
            // pass on nothing.
            let mut inherited = Vec::with_capacity(specials.len());
            for (master, _) in specials {
                crate::work::check()?;
                inherited.push(if self.propagates { inherited_anchors(&out, master, self.data, notes) } else { Inherited::new() });
            }
            for ((master, _), inherited) in specials.iter().zip(&inherited) {
                crate::work::check()?;
                out = Cow::Owned(decompose_master(&out, None, master, inherited, notes));
            }
            out = self.run_on_sources(out, post, Some(&drawn), notes)?;
        }
        Ok(out)
    }

    /// `out` with `steps` run on every source. With `drawn`, the special layers begin with their decomposed shapes.
    fn run_on_sources<'f>(
        &self,
        mut out: Cow<'f, Font>,
        steps: &[FilterStep],
        drawn: Option<&DrawnLayers>,
        notes: &mut Vec<String>,
    ) -> Result<Cow<'f, Font>> {
        // What the filters go by is chosen for all sources at once, from what the steps before have made of them.
        let together = steps.iter().any(|step| step.keeps_compatible() && step.alike().is_some());
        for (at, steps) in steps.chunks(if together { 1 } else { steps.len().max(1) }).enumerate() {
            let drawn = drawn.filter(|_| at == 0);
            let chosen = steps.first().filter(|_| together).and_then(FilterStep::alike).map(|filter| self.chosen(&out, drawn, filter));
            let chosen = chosen.unwrap_or_default();
            for (master, _) in self.specials {
                crate::work::check()?;
                out = Cow::Owned(run_filters(out.into_owned(), master, steps, chosen.get(master), notes)?);
            }
            for (master, layers) in self.specials {
                crate::work::check()?;
                out = Cow::Owned(filter_special_layers(out.into_owned(), master, layers, steps, (drawn, &chosen), notes)?);
            }
        }
        Ok(out)
    }

    /// The corners Round Corners rounds, or the edges Offset Curve finds inside other ink, in the sources of the glyphs
    /// [`VariableSteps::alike`].
    fn chosen(&self, font: &Font, drawn: Option<&DrawnLayers>, filter: Alike) -> Chosen {
        let mut out = Chosen::new();
        for glyph in with_bases(font, self.alike) {
            let mut layers: Vec<Layer> = glyph.layers.iter().filter(|layer| layer.is_source_layer()).cloned().collect();
            for layer in &mut layers {
                if let Some(shapes) = drawn.and_then(|drawn| drawn.get(&(glyph.name.clone(), layer.id.clone()))) {
                    layer.shapes.clone_from(shapes);
                }
                // The filters run on locked paths too.
                for shape in &mut layer.shapes {
                    if let Shape::Path(path) = shape {
                        path.info.locked = false;
                    }
                }
            }
            let all: Vec<&Layer> = layers.iter().collect();
            let places = match filter {
                Alike::RoundCorners => corners_alike(&all, false),
                Alike::OffsetCurve => covered_alike(&all),
            };
            for (layer, places) in layers.into_iter().zip(places) {
                out.entry(layer.id).or_default().insert(glyph.name.clone(), places);
            }
        }
        out
    }
}

/// The glyphs `names` and all that they are built from, each once.
fn with_bases<'f>(font: &'f Font, names: &[String]) -> Vec<&'f Glyph> {
    let mut out: Vec<&Glyph> = Vec::new();
    let mut seen: HashSet<&str> = HashSet::new();
    let mut next: Vec<&Glyph> = names.iter().filter_map(|name| font.glyph(name)).map(|glyph| &**glyph).collect();
    while let Some(glyph) = next.pop() {
        if !seen.insert(glyph.name.as_str()) {
            continue;
        }
        out.push(glyph);
        let shapes = glyph.layers.iter().filter(|layer| layer.is_source_layer()).flat_map(|layer| &layer.shapes);
        let bases = shapes.filter_map(|shape| match shape {
            Shape::Component(component) => font.glyph(&component.glyph),
            _ => None,
        });
        next.extend(bases.map(|glyph| &**glyph));
    }
    out
}

/// What [`VariableSteps::chosen`] gives, as (shape, node), by layer id and glyph name.
type Chosen = HashMap<String, HashMap<String, Places>>;

/// `steps` in the form that keeps the masters alike, where a filter has one.
fn keeping_compatible(mut steps: Vec<FilterStep>) -> Vec<FilterStep> {
    for step in &mut steps {
        let has_one = step.alike().is_some();
        if let FilterStep::BuiltIn { keep_compatible, .. } = step {
            *keep_compatible = has_one;
        }
    }
    steps
}

/// The exported glyphs of the variable font of `setting` whose sources are not compatible. None
/// for a font that cannot be checked, which the compile reports.
fn incompatible_glyph_names(font: &Font, setting: Option<usize>) -> Vec<String> {
    let list = glyphcraft_compile::var::incompatible_glyphs(font, setting).unwrap_or_default();
    list.into_iter().map(|(name, _)| name).collect()
}

/// `font` with each of the `broken` glyphs that is compatible in `again` taken from there, and one
/// warning naming them. `which`: the filters that ran in another form.
fn take_compatible(
    mut font: Font,
    again: &Font,
    setting: Option<usize>,
    (broken, which): (Vec<String>, &[Alike]),
    warnings: &mut Vec<String>,
) -> Font {
    let still: HashSet<String> = incompatible_glyph_names(again, setting).into_iter().collect();
    let mut taken = Vec::new();
    for name in broken.into_iter().filter(|name| !still.contains(name)) {
        let (Some(new), Ok(mut glyph)) = (again.glyph(&name), font.glyph_mut(&name)) else { continue };
        *glyph = (**new).clone();
        taken.push(name);
    }
    if !taken.is_empty() {
        let list = taken.iter().take(MAX_NAMED_GLYPHS).map(|n| format!("`{n}`")).collect::<Vec<_>>().join(", ");
        let more = taken.len().saturating_sub(MAX_NAMED_GLYPHS);
        let rest = if more > 0 { format!(" and {more} more") } else { String::new() };
        let (filters, how) = match (which.contains(&Alike::OffsetCurve), which.contains(&Alike::RoundCorners)) {
            (true, true) => ("Offset Curve and Round Corners", "they ran with Keep Compatible and Compatible Outlines"),
            (false, true) => ("Round Corners", "it ran with Compatible Outlines"),
            _ => ("Offset Curve", "it ran with Keep Compatible"),
        };
        warnings.push(format!("after {filters} the masters of {list}{rest} no longer matched, so {how} on these glyphs"));
    }
    font
}

/// Whether a Filter or PreFilter value asks for something: an empty text does not.
fn asks(value: &PValue) -> bool {
    value.as_str().is_none_or(|text| !text.trim().is_empty())
}

/// Whether the font or one of its masters has a Filter or PreFilter parameter with a value, besides
/// one Filter of the font for each string of `extra`.
fn has_other_filters(font: &Font, extra: &[String]) -> bool {
    let has = |params: &Params, name: &str| params.all(name).any(asks);
    let mut extra: Vec<&str> = extra.iter().map(String::as_str).collect();
    let mut own_filter = false;
    for value in font.info.params.all(FILTER) {
        match extra.iter().position(|text| value.as_str() == Some(*text)) {
            Some(i) => {
                extra.swap_remove(i);
            }
            None => own_filter |= asks(value),
        }
    }
    own_filter || has(&font.info.params, PRE_FILTER) || font.masters.iter().any(|m| has(&m.params, FILTER) || has(&m.params, PRE_FILTER))
}

/// The parameters of the static instance `job` builds.
fn instance_params<'a>(font: &'a Font, job: &Job) -> Option<&'a Params> {
    let Target::Instance(i) = job.target else { return None };
    font.instances.get(i).map(|inst| &inst.params)
}

/// Whether `job` is an instance whose Save as TrueType parameter is on.
pub fn saves_as_truetype(font: &Font, job: &Job) -> bool {
    instance_params(font, job).and_then(|p| p.get(SAVE_AS_TRUETYPE)).and_then(param_flag) == Some(true)
}

/// The outline formats and containers of `job`'s files: `flavours` and `containers`, except that
/// Save as TrueType makes an instance TrueType and Webfont Formats lists its containers.
pub(crate) fn instance_outputs(
    font: &Font,
    job: &Job,
    flavours: &[Flavour],
    containers: &[Container],
    warnings: &mut Vec<String>,
) -> (Vec<Flavour>, Vec<Container>) {
    let flavours = if saves_as_truetype(font, job) { vec![Flavour::TrueType] } else { flavours.to_vec() };
    let listed = instance_params(font, job).and_then(|p| webfont_containers(p, &job.label, warnings));
    (flavours, listed.unwrap_or_else(|| containers.to_vec()))
}

/// The containers of the variable font of `setting`: `containers`, or what its Webfont Formats
/// parameter lists.
pub fn setting_containers(font: &Font, setting: Option<usize>, containers: &[Container], warnings: &mut Vec<String>) -> Vec<Container> {
    setting
        .and_then(|i| font.instances.get(i))
        .and_then(|inst| webfont_containers(&inst.params, &inst.name, warnings))
        .unwrap_or_else(|| containers.to_vec())
}

/// The containers Webfont Formats lists; `TTF` is a plain font file. What cannot be written is
/// reported, and `None` when nothing is left.
fn webfont_containers(params: &Params, label: &str, warnings: &mut Vec<String>) -> Option<Vec<Container>> {
    let value = params.get(WEBFONT_FORMATS)?;
    let Some(names) = glyphcraft_fontinfo::value::lines(value) else {
        warnings.push(format!("{label}: `{WEBFONT_FORMATS}` was not applied: its value is not a list of text"));
        return None;
    };
    let mut out = Vec::new();
    for name in names {
        let container = match name.trim().to_ascii_uppercase().as_str() {
            "" => continue,
            "TTF" => Container::Plain,
            "WOFF" => Container::Woff,
            "WOFF2" => Container::Woff2,
            "EOT" => {
                warnings.push(format!("{label}: `{WEBFONT_FORMATS}`: EOT files are not written"));
                continue;
            }
            other => {
                let other: String = other.chars().take(20).collect();
                warnings.push(format!("{label}: `{WEBFONT_FORMATS}`: \"{other}\" is no web font format"));
                continue;
            }
        };
        if !out.contains(&container) {
            out.push(container);
        }
    }
    (!out.is_empty()).then_some(out)
}

/// The id of the master whose layers `target` draws: the master itself, or the one a static
/// instance sits at (in a font interpolated at the instance, its only one). `None` for anything
/// else.
fn target_master(font: &Font, target: &Target) -> Option<String> {
    match target {
        Target::Master(id) => font.master(id).ok().map(|m| m.id.clone()),
        Target::Instance(i) => {
            let inst = font.instances.get(*i).filter(|inst| inst.kind.is_none())?;
            let at = |m: &&glyphcraft_model::Master| {
                (0..font.axes.len()).all(|a| {
                    let (x, y) = (m.location.design(&font.axes, a), inst.location.design(&font.axes, a));
                    (x - y).abs() <= SAME_LOCATION
                })
            };
            font.masters.iter().find(at).map(|m| m.id.clone())
        }
    }
}

/// The parameters of the master `master`.
fn master_params<'a>(font: &'a Font, master: &str) -> Option<&'a Params> {
    font.masters.iter().find(|m| m.id == master).map(|m| &m.params)
}

/// The parameter lists of the font, the target master (`master`) and the instance, in that order.
fn levels<'a>(font: &'a Font, master: Option<&'a Params>, target: &Target) -> [Option<&'a Params>; 3] {
    let instance = match target {
        Target::Instance(i) => font.instances.get(*i).map(|inst| &inst.params),
        Target::Master(_) => None,
    };
    [Some(&font.info.params), master, instance]
}

/// Every enabled `name` string of `levels`, in order. A value that is not text is skipped with a
/// warning; an empty one, and an [`AUTOHINTING`] one, silently.
fn filter_strings(levels: &[Option<&Params>; 3], name: &'static str, warnings: &mut Vec<String>) -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    for params in levels.iter().flatten() {
        for value in params.all(name) {
            match value.as_str() {
                Some(text) if text.trim().is_empty() || autohinting_name(text) => {}
                Some(text) => out.push((name, text.to_string())),
                None => warnings.push(format!("a {name} parameter that is not text was not used")),
            }
        }
    }
    out
}

/// The Scale to UPM value that applies: the instance's, else the master's, else the font's.
fn scale_target(levels: &[Option<&Params>; 3], warnings: &mut Vec<String>) -> Option<u16> {
    let value = levels.iter().rev().flatten().find_map(|p| p.get(SCALE_TO_UPM))?;
    let upm = match value {
        PValue::Number(n) => match n.value() {
            Num::Int(i) => u16::try_from(i).ok(),
            Num::Float(f) if f.is_finite() && f.fract() == 0.0 && (0.0..=f64::from(u16::MAX)).contains(&f) => {
                // In range and whole, checked above.
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                Some(f as u16)
            }
            Num::Float(_) => None,
        },
        PValue::String(s) => s.as_str().trim().parse::<u16>().ok(),
        _ => None,
    };
    match upm.filter(|u| glyphcraft_fontinfo::UPM_RANGE.contains(u)) {
        Some(u) => Some(u),
        None => {
            warnings.push(format!(
                "the {SCALE_TO_UPM} parameter was not used: its value must be a whole number from {} to {}",
                glyphcraft_fontinfo::UPM_RANGE.start(),
                glyphcraft_fontinfo::UPM_RANGE.end()
            ));
            None
        }
    }
}

// ── Autohinting ─────────────────────────────────────────────────────────────────────────────────

/// Whether the filter string `text` names [`AUTOHINTING`].
fn autohinting_name(text: &str) -> bool {
    text.split(';').next().is_some_and(|name| name.trim() == AUTOHINTING)
}

/// Whether a Filter or PreFilter string of `levels` names [`AUTOHINTING`]. It takes no
/// arguments; any it is given are ignored with a warning.
fn autohinting_asked(levels: &[Option<&Params>; 3], warnings: &mut Vec<String>) -> bool {
    let mut asked = false;
    for params in levels.iter().flatten() {
        for name in [PRE_FILTER, FILTER] {
            for text in params.all(name).filter_map(|v| v.as_str()).filter(|t| autohinting_name(t)) {
                asked = true;
                if text.split(';').skip(1).any(|item| !item.trim().is_empty()) {
                    warnings.push(format!("the {name} parameter \"{text}\" takes no arguments; they were ignored"));
                }
            }
        }
    }
    asked
}

/// `font` with the Autohint parameter of `job`'s instance on. A master's export has no such
/// parameter: the request is reported and `font` returned as it was.
fn autohint_on(font: Font, job: &Job, warnings: &mut Vec<String>) -> Font {
    let Target::Instance(i) = &job.target else {
        warnings.push(format!(
            "the {AUTOHINTING} filter string was not used for {}: it turns on the Autohint parameter of an instance, and a master has none; turn on Autohint in the export options instead",
            job.label
        ));
        return font;
    };
    with_autohint(font, *i)
}

/// `font` with the Autohint parameter of the export at `index` on.
fn with_autohint(mut font: Font, index: usize) -> Font {
    if let Some(instance) = Arc::make_mut(&mut font.instances).get_mut(index) {
        instance.params.set(AUTOHINT, PValue::Number(Number::int(1)));
    }
    font
}

// ── running filter strings ──────────────────────────────────────────────────────────────────────

/// One Filter or PreFilter string to run.
enum FilterStep {
    /// A built-in filter, run through `filter.apply`. `keep_compatible` runs one that has such a form
    /// ([`Alike`]) so that the masters still match.
    BuiltIn { param: &'static str, text: String, keep_compatible: bool },
    /// An installed filter module.
    Module(ModuleStep),
}

impl FilterStep {
    /// Whether it moves a drawing as a whole and keeps its shapes.
    fn moves_whole(&self) -> bool {
        matches!(self, FilterStep::BuiltIn { text, .. } if text.split(';').next().is_some_and(|name| name.trim() == "Transformations"))
    }

    fn alike(&self) -> Option<Alike> {
        match self {
            FilterStep::BuiltIn { text, .. } => alike(text),
            FilterStep::Module(_) => None,
        }
    }

    fn keeps_compatible(&self) -> bool {
        matches!(self, FilterStep::BuiltIn { keep_compatible: true, .. })
    }
}

/// A filter module named by a filter string, with its parameters resolved.
struct ModuleStep {
    param: &'static str,
    text: String,
    plugin: Arc<Plugin>,
    call: FilterCall,
    params: Map<String, Value>,
}

/// The strings of `strings` that can run, in order. A string naming a built-in filter that cannot
/// be read, or one without an export string form (Extrude), is skipped with a warning, and so is
/// a module string with parameters the module cannot take. A string whose name is neither a
/// built-in filter nor an installed filter module that may run is an error.
fn usable(strings: Vec<(&'static str, String)>, warnings: &mut Vec<String>) -> Result<Vec<FilterStep>> {
    let modules = ModuleScope::current();
    let mut out = Vec::with_capacity(strings.len());
    for (param, text) in strings {
        let builtin_error = match crate::cmd::filter::parse_filter_string(&text) {
            Ok(_) => {
                out.push(FilterStep::BuiltIn { param, text, keep_compatible: false });
                continue;
            }
            Err(e) => e,
        };
        let call = match module_filter::parse_filter_string(&text) {
            Ok(call) if !is_builtin(&call.name) => call,
            // Unreadable, or a built-in filter's string with a problem: the built-in reading
            // says what is wrong.
            _ => {
                warnings.push(format!("the {param} parameter \"{text}\" was not used: {builtin_error}"));
                continue;
            }
        };
        let plugin = module_for(param, &text, &call.name, modules.as_deref())?;
        match call.params_for(plugin.manifest()) {
            Ok(params) => out.push(FilterStep::Module(ModuleStep { param, text, plugin, call, params })),
            Err(e) => warnings.push(format!("the {param} parameter \"{text}\" was not used: {e}")),
        }
    }
    Ok(out)
}

/// Whether `name` is a built-in filter, with an export string form or without one, or the
/// [`AUTOHINTING`] app function.
fn is_builtin(name: &str) -> bool {
    autohinting_name(name) || crate::cmd::filter::parse_filter_string(name).is_ok() || glyphcraft_pathops::filters::find(name).is_some()
}

/// The installed filter module `name` names (its id, else its name exactly, else its name with
/// ASCII case ignored), when it may run. Every other case refuses the export with a message
/// naming it.
fn module_for(param: &'static str, text: &str, name: &str, modules: Option<&ModuleSet>) -> Result<Arc<Plugin>> {
    let refuse = |message: String| EngineError::BadParams { command: param.into(), message: format!("the {param} parameter \"{text}\" {message}") };
    let filters = modules.map(|m| m.filters.as_slice()).unwrap_or_default();
    let found = match filters.iter().find(|m| m.plugin.id() == name) {
        Some(m) => Some(m),
        None => {
            let exact: Vec<&ModuleEntry> = filters.iter().filter(|m| m.plugin.manifest().name == name).collect();
            let named =
                if exact.is_empty() { filters.iter().filter(|m| m.plugin.manifest().name.eq_ignore_ascii_case(name)).collect() } else { exact };
            match named.as_slice() {
                [] => None,
                [one] => Some(*one),
                several => {
                    let ids: Vec<&str> = several.iter().map(|m| m.plugin.id()).collect();
                    return Err(refuse(format!("names `{name}`, which several filter modules are called: give the id of one ({})", ids.join(", "))));
                }
            }
        }
    };
    let Some(module) = found else {
        return Err(refuse(format!("names `{name}`, which is neither a built-in filter nor an installed filter module")));
    };
    match &module.runnable {
        Ok(()) => Ok(Arc::clone(&module.plugin)),
        Err(e) => Err(refuse(format!("names a filter module that cannot run: {e}"))),
    }
}

/// `font` with each of `steps` run on the master layers of `master`, in order. A string that
/// cannot be run is skipped with a warning. `chosen`: what [`VariableSteps::chosen`] gives for each glyph, where the masters are to match.
fn run_filters(
    mut font: Font,
    master: &str,
    steps: &[FilterStep],
    chosen: Option<&HashMap<String, Places>>,
    warnings: &mut Vec<String>,
) -> Result<Font> {
    unlock(&mut font, master);
    bake_origin(&mut font, master);
    let mut s = crate::Session::new();
    s.push_document(font, None);
    let layers = [master.to_string()];
    for step in steps {
        match step {
            FilterStep::BuiltIn { param, text, keep_compatible } => {
                let result = match step.alike().filter(|_| *keep_compatible) {
                    Some(Alike::OffsetCurve) => run_offset_compatible(&mut s, text, &layers, chosen),
                    Some(Alike::RoundCorners) => match chosen {
                        Some(corners) => run_round_compatible(&mut s, text, master, corners).map(|()| Value::Null),
                        None => Ok(Value::Null),
                    },
                    None => run_filter_string(&mut s, text, &layers),
                };
                match result {
                    Ok(result) => left_as_they_were(&result, param, text, warnings),
                    Err(e) => warnings.push(format!("the {param} parameter \"{text}\" was not used: {e}")),
                }
            }
            FilterStep::Module(m) => run_module(&mut s, master, m, warnings)?,
        }
    }
    Ok(s.font()?.clone())
}

/// Runs the module of `step` on the `master` layer of every glyph its scope lets through, and
/// applies every new layer in one edit. A module that fails on any glyph changes nothing, with a
/// warning naming the glyph.
fn run_module(s: &mut crate::Session, master: &str, step: &ModuleStep, warnings: &mut Vec<String>) -> Result<()> {
    let mut changed: Vec<(String, Layer)> = Vec::new();
    {
        let font = s.font()?;
        for glyph in font.glyphs.iter() {
            if !step.call.applies_to(&glyph.name) {
                continue;
            }
            let Some(layer) = glyph.layer(master) else { continue };
            match module_filter::run_on_layer(&step.plugin, font, glyph, &layer.resolved(), &step.params) {
                Ok((new, _log)) => changed.push((glyph.name.clone(), new)),
                Err(e) => {
                    warnings.push(format!("the {} parameter \"{}\" was not used: on `{}`, {e}", step.param, step.text, glyph.name));
                    return Ok(());
                }
            }
        }
    }
    if changed.is_empty() {
        return Ok(());
    }
    s.edit(&step.plugin.manifest().name, |font| {
        for (name, new) in changed {
            let mut glyph = font.glyph_mut(&name)?;
            if let Some(layer) = glyph.layer_mut(master) {
                *layer = new;
            }
        }
        Ok(())
    })
}

/// Warns about the glyphs a filter run left as they were for a reason other than having no
/// layer for the master.
fn left_as_they_were(result: &Value, param: &str, text: &str, warnings: &mut Vec<String>) {
    let Some(skipped) = result.get("skipped").and_then(Value::as_array) else { return };
    let failed: Vec<(&str, &str)> = skipped
        .iter()
        .filter_map(|v| Some((v.get("glyph")?.as_str()?, v.get("reason").and_then(Value::as_str).unwrap_or(""))))
        .filter(|(_, reason)| !reason.contains("no such layer"))
        .collect();
    let Some((first, reason)) = failed.first() else { return };
    let more = failed.len().saturating_sub(1);
    let others =
        if more == 0 { String::new() } else { format!(" and {more} {glyphs}", glyphs = glyphcraft_model::noun(more, "more glyph", "more glyphs")) };
    warnings.push(format!("the {param} parameter \"{text}\" left `{first}`{others} as they were: {reason}"));
}

fn shape_locked(shape: &Shape) -> bool {
    match shape {
        Shape::Path(p) => p.info.locked,
        Shape::Component(c) => c.info.locked,
        _ => false,
    }
}

/// Unlocks every glyph, and the locked paths, components and anchors of the master layers of
/// `master`.
pub fn unlock(font: &mut Font, master: &str) {
    let locked: Vec<usize> = font
        .glyphs
        .iter()
        .enumerate()
        .filter(|(_, g)| {
            g.info.locked || g.layer(master).is_some_and(|l| l.shapes.iter().any(shape_locked) || l.anchors.iter().any(|a| a.info.locked))
        })
        .map(|(i, _)| i)
        .collect();
    for i in locked {
        let Some(mut g) = font.glyphs.get_mut_at(i) else { continue };
        if g.info.locked {
            g.info.locked = false;
        }
        if let Some(layer) = g.layer_mut(master) {
            for shape in layer.shapes.iter_mut().filter(|s| shape_locked(s)) {
                match shape {
                    Shape::Path(p) => p.info.locked = false,
                    Shape::Component(c) => c.info.locked = false,
                    _ => {}
                }
            }
            for a in layer.anchors.iter_mut().filter(|a| a.info.locked) {
                a.info.locked = false;
            }
        }
    }
}

// ── color layers in a static export ──────────────────────────────────────────────────────────────

/// The shapes of one color layer in the parts that are filtered each on its own.
struct ColorShapes {
    glyph: String,
    layer: String,
    parts: Vec<Vec<Shape>>,
    /// Whether its shapes have their own colors.
    full: bool,
    /// Whether the shapes were moved by the layer's origin.
    placed: bool,
}

/// The color layers of `g` at `master` that hold outlines, with whether every shape has its own color.
fn color_layers<'a>(g: &'a Glyph, master: &str) -> impl Iterator<Item = (&'a Layer, bool)> {
    glyphcraft_color::layers::static_color_layers(g, master).into_iter().filter(|(l, _)| !l.shapes.is_empty()).filter_map(|(l, kind)| match kind {
        ColorLayerKind::Palette(_) => Some((l, false)),
        ColorLayerKind::FullColor => Some((l, true)),
        ColorLayerKind::IColor(_) | ColorLayerKind::Svg => None,
    })
}

/// What the filters change in the color layers of `font` at `master`. A layer in one color is one part, its
/// components decomposed. In a full-color layer the paths that follow each other with the same look are one part, so
/// that no filter joins shapes of different colors. Left out, with a warning: a full-color layer with components, which
/// stand for the colored drawings of their glyphs, and a layer whose corners, caps or smart components are not drawn.
fn color_shapes(font: &Font, master: &str, warnings: &mut Vec<String>) -> Vec<ColorShapes> {
    let mut out = Vec::new();
    let mut kept: Vec<&str> = Vec::new();
    if !font.glyphs.iter().any(|g| color_layers(g, master).next().is_some()) {
        return out;
    }
    let mut bases = font.clone();
    bake_origin(&mut bases, master);
    for g in font.glyphs.iter() {
        for (layer, full) in color_layers(g, master) {
            // The font has the glyph of this color already, and the filters change that glyph.
            let made = format!("{}.color", g.name);
            if let [Shape::Component(c)] = layer.shapes.as_slice()
                && !full
                && c.glyph.strip_prefix(&made).is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
                && c.affine() == Affine::IDENTITY
            {
                continue;
            }
            let undrawn = layer.info.hints.iter().any(|h| glyphcraft_model::attach::used_glyph(h).is_some())
                || layer.shapes.iter().any(|s| matches!(s, Shape::Component(c) if !c.info.smart_values.is_empty()));
            let parts = if undrawn {
                None
            } else if full {
                let alike = |a: &Shape, b: &Shape| matches!((a, b), (Shape::Path(a), Shape::Path(b)) if a.info.attrs == b.info.attrs);
                let paths = layer.shapes.iter().all(|s| matches!(s, Shape::Path(_)));
                paths.then(|| layer.shapes.chunk_by(alike).map(<[Shape]>::to_vec).collect())
            } else {
                as_paths(&bases, &layer.shapes, master).ok().map(|shapes| vec![shapes])
            };
            let Some(mut parts) = parts else {
                kept.push(&g.name);
                continue;
            };
            let origin = layer.anchors.iter().rfind(|a| a.name == glyphcraft_model::ORIGIN_ANCHOR && a.x.is_finite() && a.y.is_finite());
            let placed = origin.is_some() && !glyphcraft_model::is_ufo_family(font.source.format);
            if let Some(origin) = origin.filter(|_| placed) {
                for shape in parts.iter_mut().flatten() {
                    if let Shape::Path(path) = shape {
                        for n in &mut path.nodes {
                            n.x -= origin.x;
                            n.y -= origin.y;
                        }
                    }
                }
            }
            out.push(ColorShapes { glyph: g.name.clone(), layer: layer.id.clone(), parts, full, placed });
        }
    }
    if let Some(first) = kept.first() {
        let more = kept.len().saturating_sub(1);
        let others = if more == 0 { String::new() } else { format!(" and {more} more") };
        let note = format!(
            "the {FILTER} and {PRE_FILTER} parameters did not change the color layer of `{first}`{others}, which has components, corners or caps"
        );
        if !warnings.contains(&note) {
            warnings.push(note);
        }
    }
    out
}

/// `font` with `steps` run on `colors` ([`color_shapes`]), one after the other. Transformations measures the drawing it
/// moves, so it gets all color layers of a glyph as one drawing; any other filter gets each part on its own.
fn filter_color_layers(mut font: Font, master: &str, mut colors: Vec<ColorShapes>, steps: &[FilterStep], warnings: &mut Vec<String>) -> Result<Font> {
    if colors.is_empty() {
        return Ok(font);
    }
    // The parts of each glyph over all its layers.
    let mut parts: HashMap<String, Vec<(usize, usize)>> = HashMap::new();
    for (c, color) in colors.iter().enumerate() {
        parts.entry(color.glyph.clone()).or_default().extend((0..color.parts.len()).map(|p| (c, p)));
    }
    if let Some(first) = parts.iter().filter(|(_, p)| p.len() > MAX_COLOR_PASSES).map(|(name, _)| name).min() {
        warnings.push(format!(
            "`{first}` has more than {MAX_COLOR_PASSES} colored shapes; the {FILTER} parameters changed only the first {MAX_COLOR_PASSES}"
        ));
    }
    for step in steps {
        let step = std::slice::from_ref(step);
        if step.iter().any(FilterStep::moves_whole) {
            let whole = parts.iter().map(|(name, at)| (name.as_str(), at.as_slice())).collect::<Vec<_>>();
            filter_color_parts(&font, master, &mut colors, &whole, step, warnings)?;
            continue;
        }
        let passes = parts.values().map(Vec::len).max().unwrap_or(0);
        for k in 0..passes.min(MAX_COLOR_PASSES) {
            let one = parts.iter().filter_map(|(name, at)| Some((name.as_str(), at.get(k..k.checked_add(1)?)?))).collect::<Vec<_>>();
            filter_color_parts(&font, master, &mut colors, &one, step, warnings)?;
        }
    }
    for color in colors {
        let Ok(mut g) = font.glyph_mut(&color.glyph) else { continue };
        if let Some(slot) = g.layers.iter_mut().find(|l| l.id == color.layer) {
            slot.shapes = color.parts.into_iter().flatten().collect();
            slot.anchors.retain(|a| a.name != glyphcraft_model::ORIGIN_ANCHOR || !color.placed);
        }
    }
    Ok(font)
}

/// `steps` run on `drawings`, each a glyph's name and the parts of `colors` that are one drawing, in a temporary master
/// that is a copy of `master`, as [`filter_special_layers`] does.
fn filter_color_parts(
    font: &Font,
    master: &str,
    colors: &mut [ColorShapes],
    drawings: &[(&str, &[(usize, usize)])],
    steps: &[FilterStep],
    warnings: &mut Vec<String>,
) -> Result<()> {
    crate::work::check()?;
    let Some(template) = font.masters.iter().find(|m| m.id == master).cloned() else { return Ok(()) };
    let tmp = unused_master_id(font, master);
    let mut work = font.clone();
    Arc::make_mut(&mut work.masters).push(Master { id: tmp.clone(), ..template });
    for &(name, at) in drawings {
        let Some(first) = at.first().and_then(|(c, _)| colors.get(*c)) else { continue };
        let Ok(mut g) = work.glyph_mut(name) else { continue };
        let Some(mut copy) = g.layers.iter().find(|l| l.id == first.layer).cloned() else { continue };
        copy.id.clone_from(&tmp);
        copy.master.clone_from(&tmp);
        // The filters change master layers.
        copy.info.attrs = glyphcraft_color::layers::with_kind(&copy.info.attrs, None);
        copy.shapes = at.iter().filter_map(|&(c, p)| colors.get(c)?.parts.get(p)).flatten().cloned().collect();
        // The shapes are where the origin puts them already.
        copy.anchors.retain(|a| a.name != glyphcraft_model::ORIGIN_ANCHOR);
        g.layers.push(copy);
    }
    let mut notes = Vec::new();
    let filtered = run_filters(work, &tmp, steps, None, &mut notes)?;
    // What a filter can't do to some letters has been said of their normal drawings, not that it didn't run at all.
    for note in notes.into_iter().filter(|note| note.contains(" was not used: ")) {
        let note = format!("color layers: {note}");
        if !warnings.contains(&note) {
            warnings.push(note);
        }
    }
    for &(name, at) in drawings {
        let Some(new) = filtered.glyph(name).and_then(|g| g.layer(&tmp)) else { continue };
        let mut shapes = new.shapes.iter().cloned();
        if let [(c, p)] = at {
            let Some(color) = colors.get_mut(*c) else { continue };
            let full = color.full;
            let Some(part) = color.parts.get_mut(*p) else { continue };
            let look = part.iter().find_map(|s| if let Shape::Path(path) = s { Some(path.info.attrs.clone()) } else { None });
            *part = shapes.collect();
            // A filter gives the look of a path to one of the paths it makes of it, or to none.
            if let Some(look) = look.filter(|_| full) {
                for shape in part {
                    if let Shape::Path(path) = shape
                        && path.info.attrs == ShapeAttrs::default()
                    {
                        path.info.attrs = look.clone();
                    }
                }
            }
            continue;
        }
        let before: usize = at.iter().filter_map(|&(c, p)| colors.get(c)?.parts.get(p)).map(Vec::len).sum();
        if before != new.shapes.len() {
            continue;
        }
        for &(c, p) in at {
            if let Some(part) = colors.get_mut(c).and_then(|color| color.parts.get_mut(p)) {
                *part = shapes.by_ref().take(part.len()).collect();
            }
        }
    }
    Ok(())
}

// ── special layers in a variable export ─────────────────────────────────────────────────────────

/// Special layers of one master: each glyph's name with the ids of its layers.
type SpecialLayers = Vec<(String, Vec<String>)>;
/// Decomposed shapes by glyph name and layer id.
type DrawnLayers = HashMap<(String, String), Vec<Shape>>;

/// The intermediate and alternate layers of `master` that draw an outline, by glyph name: the ids
/// of each glyph's layers, in layer order. Backup, colour and empty layers are left alone.
fn special_layers(font: &Font, master: &str) -> SpecialLayers {
    font.glyphs
        .iter()
        .filter_map(|g| {
            let ids: Vec<String> = g.layers.iter().filter(|l| is_filtered_special(l, master)).map(|l| l.id.clone()).collect();
            (!ids.is_empty()).then(|| (g.name.clone(), ids))
        })
        .collect()
}

fn is_filtered_special(l: &Layer, master: &str) -> bool {
    l.master == master && is_special(l) && !l.shapes.is_empty()
}

/// Whether `l` is an intermediate or alternate layer with outlines.
pub fn is_special(l: &Layer) -> bool {
    let a = &l.info.attrs;
    !l.is_master_layer() && glyphcraft_model::pinned::is_outline_layer(l) && (!a.coordinates.is_empty() || !a.axis_rules.is_empty())
}

/// The shapes of every special layer in `specials` as Filter strings see them, by glyph name and
/// layer id: corner, cap and smart components drawn ([`glyphcraft_compile::prepare_source`]),
/// then each component replaced by the outline it draws. In an intermediate layer a component is
/// drawn at the layer's location, interpolated from its base glyph's sources; in an alternate
/// layer from its base glyph's master layer. A component that cannot be drawn stays, with a
/// warning.
fn decompose_special_layers(font: &Font, specials: &[(String, SpecialLayers)], warnings: &mut Vec<String>) -> DrawnLayers {
    if specials.iter().all(|(_, layers)| layers.is_empty()) {
        return HashMap::new();
    }
    let prepared = glyphcraft_compile::prepare_source(font, warnings);
    let mut out = HashMap::new();
    let mut kept: Vec<(String, String)> = Vec::new();
    for (master, layers) in specials {
        for (name, ids) in layers {
            let Some(g) = prepared.glyph(name) else { continue };
            for id in ids {
                let Some(layer) = g.layers.iter().find(|l| l.id == *id) else { continue };
                let location: Option<std::collections::BTreeMap<String, f64>> = glyphcraft_model::pinned::intermediate_location(&prepared, layer)
                    .map(|at| prepared.axes.iter().zip(at).map(|(a, v)| (a.tag.clone(), v)).collect());
                let mut shapes = Vec::with_capacity(layer.shapes.len());
                for shape in &layer.shapes {
                    let Shape::Component(c) = shape else {
                        shapes.push(shape.clone());
                        continue;
                    };
                    let mut c = c.clone();
                    if let Some(at) = &location
                        && c.location().is_none()
                    {
                        c.set_location(at);
                    }
                    match glyphcraft_model::pinned::component_paths(&prepared, &c, master) {
                        Ok(paths) => shapes.extend(paths.into_iter().map(Shape::Path)),
                        Err(why) => {
                            kept.push((name.clone(), why));
                            shapes.push(shape.clone());
                        }
                    }
                }
                out.insert((name.clone(), id.clone()), shapes);
            }
        }
    }
    if let Some((first, why)) = kept.first() {
        let more = kept.len().saturating_sub(1);
        let others = if more == 0 { String::new() } else { format!(" and {more} more") };
        warnings.push(format!("a special layer of `{first}`{others} kept components for the Filter parameters: {why}"));
    }
    out
}

/// A master id `font` does not use, for the copy of `master` special layers are filtered under.
fn unused_master_id(font: &Font, master: &str) -> String {
    let taken = |id: &str| font.masters.iter().any(|m| m.id == id) || font.glyphs.iter().any(|g| g.layers.iter().any(|l| l.id == id));
    let mut id = format!("{master}.export-filter");
    let mut n = 0usize;
    while taken(&id) && n < MAX_SPECIAL_LAYER_PASSES {
        n += 1;
        id = format!("{master}.export-filter.{n}");
    }
    id
}

/// `font` with `steps` run on the special layers `layers` (glyph name, layer ids) of `master`.
/// Pass `k` copies the `k`-th of each glyph's layers into a temporary master that is a copy of
/// `master`, so the filters see its metrics, runs the filters on that master and writes each
/// result back in place of its layer. With `drawn`, a layer's shapes are first replaced by its
/// decomposed ones ([`decompose_special_layers`]).
fn filter_special_layers(
    mut font: Font,
    master: &str,
    layers: &[(String, Vec<String>)],
    steps: &[FilterStep],
    (drawn, chosen): (Option<&DrawnLayers>, &Chosen),
    warnings: &mut Vec<String>,
) -> Result<Font> {
    let passes = layers.iter().map(|(_, ids)| ids.len()).max().unwrap_or(0);
    if passes == 0 {
        return Ok(font);
    }
    if passes > MAX_SPECIAL_LAYER_PASSES {
        let over: Vec<&str> = layers.iter().filter(|(_, ids)| ids.len() > MAX_SPECIAL_LAYER_PASSES).map(|(n, _)| n.as_str()).collect();
        warnings.push(format!(
            "`{}` has more than {MAX_SPECIAL_LAYER_PASSES} special layers under one master; the filters ran on the first {MAX_SPECIAL_LAYER_PASSES}",
            over.join("`, `")
        ));
    }
    let Some(template) = font.masters.iter().find(|m| m.id == master).cloned() else { return Ok(font) };
    let tmp = unused_master_id(&font, master);
    for k in 0..passes.min(MAX_SPECIAL_LAYER_PASSES) {
        crate::work::check()?;
        let mut work = font.clone();
        Arc::make_mut(&mut work.masters).push(Master { id: tmp.clone(), ..template.clone() });
        let mut placed: Vec<(&str, &str)> = Vec::new();
        for (name, ids) in layers {
            let Some(id) = ids.get(k) else { continue };
            let Ok(mut g) = work.glyph_mut(name) else { continue };
            let Some(mut copy) = g.layers.iter().find(|l| l.id == *id).cloned() else { continue };
            copy.id.clone_from(&tmp);
            copy.master.clone_from(&tmp);
            if let Some(shapes) = drawn.and_then(|d| d.get(&(name.clone(), id.clone()))) {
                copy.shapes = shapes.clone();
            }
            g.layers.push(copy);
            placed.push((name.as_str(), id.as_str()));
        }
        if placed.is_empty() {
            continue;
        }
        let here = |&(name, id): &(&str, &str)| Some((name.to_string(), chosen.get(id)?.get(name)?.clone()));
        let here: HashMap<String, Places> = placed.iter().filter_map(here).collect();
        let filtered = run_filters(work, &tmp, steps, Some(&here), warnings)?;
        for (name, id) in placed {
            let Some(mut new) = filtered.glyph(name).and_then(|g| g.layer(&tmp)).cloned() else { continue };
            new.id = id.to_string();
            new.master = master.to_string();
            let Ok(mut g) = font.glyph_mut(name) else { continue };
            if let Some(slot) = g.layers.iter_mut().find(|l| l.id == id) {
                *slot = new;
            }
        }
    }
    Ok(font)
}

/// [`bake_origin_where`] for the master layers of `master`.
fn bake_origin(font: &mut Font, master: &str) {
    bake_origin_where(font, |l| l.id == master && l.master == master);
}

/// Moves the drawing of every layer `baked` picks so that its `*origin` anchor lies at (0, 0)
/// and drops the anchor, as the layer is drawn on export. Filter strings (Transformations) then
/// act on the drawing as the compiler places it, and not on the anchor that places it. A UFO's
/// anchor of that name is an ordinary one, as in the compiler.
fn bake_origin_where(font: &mut Font, baked: impl Fn(&Layer) -> bool) {
    if glyphcraft_model::is_ufo_family(font.source.format) {
        return;
    }
    // The glyph and the layer by position, and the anchor.
    let mut with_origin: Vec<(usize, usize, f64, f64)> = Vec::new();
    for (i, g) in font.glyphs.iter().enumerate() {
        for (at, layer) in g.layers.iter().enumerate().filter(|(_, l)| baked(l)) {
            if let Some(a) = layer.anchors.iter().rfind(|a| a.name == glyphcraft_model::ORIGIN_ANCHOR)
                && a.x.is_finite()
                && a.y.is_finite()
                && (a.x != 0.0 || a.y != 0.0)
            {
                with_origin.push((i, at, a.x, a.y));
            }
        }
    }
    for (i, at, ox, oy) in with_origin {
        let Some(mut g) = font.glyphs.get_mut_at(i) else { continue };
        let Some(layer) = g.layers.get_mut(at) else { continue };
        layer.anchors.retain(|a| a.name != glyphcraft_model::ORIGIN_ANCHOR);
        for a in &mut layer.anchors {
            a.x -= ox;
            a.y -= oy;
        }
        for shape in &mut layer.shapes {
            match shape {
                Shape::Path(p) => {
                    for n in &mut p.nodes {
                        n.x -= ox;
                        n.y -= oy;
                    }
                }
                Shape::Component(c) => match &mut c.transform {
                    Transform::Decomposed { pos, .. } => {
                        pos.0 -= ox;
                        pos.1 -= oy;
                    }
                    Transform::Matrix(m) => {
                        m[4] -= ox;
                        m[5] -= oy;
                    }
                },
                _ => {}
            }
        }
    }
}

// ── decomposition before Filter ─────────────────────────────────────────────────────────────────

/// `font` as Filter strings see it: corner and smart components drawn, then every component of
/// the master layers of `master` replaced by the outlines it stands for, each glyph of
/// `inherited` with the anchors given there. `drawn` is `font` with the corner
/// and smart components drawn, when the caller has it. A glyph whose components cannot be
/// resolved keeps them, with a warning.
fn decompose_master(font: &Font, drawn: Option<Font>, master: &str, inherited: &Inherited, warnings: &mut Vec<String>) -> Font {
    let mut out = drawn.unwrap_or_else(|| glyphcraft_compile::prepare_source(font, warnings).into_owned());
    let mut budget = MAX_DECOMPOSED_ELEMENTS;
    let mut changes: Vec<(usize, Vec<Shape>)> = Vec::new();
    let mut kept: Vec<(String, String)> = Vec::new();
    for (i, g) in out.glyphs.iter().enumerate() {
        let Some(layer) = g.layer(master) else { continue };
        if !layer.shapes.iter().any(|s| matches!(s, Shape::Component(_))) {
            continue;
        }
        if budget == 0 {
            kept.push((g.name.clone(), format!("the decomposed composites hold more than {MAX_DECOMPOSED_ELEMENTS} nodes in all")));
            continue;
        }
        let start = MAX_OUTLINE_ELEMENTS.min(budget);
        let mut layer_budget = start;
        let mut shapes = Vec::with_capacity(layer.shapes.len());
        let result = decompose(&out, &layer.shapes, master, (Affine::IDENTITY, Affine::IDENTITY, false), 0, &mut layer_budget, &mut shapes);
        budget = budget.saturating_sub(start.saturating_sub(layer_budget));
        match result {
            Ok(()) => changes.push((i, shapes)),
            Err(why) => kept.push((g.name.clone(), why)),
        }
    }
    if let Some((first, why)) = kept.first() {
        let more = kept.len().saturating_sub(1);
        let others = if more == 0 {
            String::new()
        } else {
            format!(" and {more} {glyphs}", glyphs = glyphcraft_model::noun(more, "more glyph", "more glyphs"))
        };
        warnings.push(format!("`{first}`{others} kept their components for the Filter parameters: {why}"));
    }
    for (i, shapes) in changes {
        let Some(mut g) = out.glyphs.get_mut_at(i) else { continue };
        if let Some(layer) = g.layer_mut(master) {
            layer.shapes = shapes;
        }
    }
    // Also where no component was left to decompose: a smart component is drawn before that.
    for i in 0..out.glyphs.len() {
        let Some(anchors) = out.glyphs.as_arcs().get(i).and_then(|g| inherited.get(&g.name)) else { continue };
        if let Some(mut g) = out.glyphs.get_mut_at(i)
            && let Some(layer) = g.layer_mut(master)
        {
            layer.anchors.clone_from(anchors);
        }
    }
    out
}

/// Anchors by glyph name.
type Inherited = HashMap<String, Vec<Anchor>>;

/// The anchors each glyph with a component in its layer of `master` has once its components, smart
/// ones included, pass theirs on. `font` still has these components. Empty for a UFO-family source
/// or when the anchors cannot be worked out (with a warning).
fn inherited_anchors(font: &Font, master: &str, data: &GlyphData, warnings: &mut Vec<String>) -> Inherited {
    if glyphcraft_model::is_ufo_family(font.source.format) {
        return Inherited::new();
    }
    let has_component =
        |name: &str| font.glyph(name).and_then(|g| g.layer(master)).is_some_and(|l| l.shapes.iter().any(|s| matches!(s, Shape::Component(_))));
    match glyphcraft_components::propagate::effective_anchors_for_master_with(font, Some(data), master) {
        Ok(m) => m
            .anchors
            .into_iter()
            .filter(|(name, _)| has_component(name))
            .map(|(name, list)| (name, list.into_iter().map(|a| Anchor::new(a.name, a.x, a.y)).collect()))
            .collect(),
        Err(e) => {
            warnings.push(format!("composites decomposed for the Filter parameters keep only their own anchors: {e}"));
            Inherited::new()
        }
    }
}

/// `shapes` of the master `master` with every component replaced by the shapes of its base glyph. A component whose base is
/// missing stays.
pub fn as_paths(font: &Font, shapes: &[Shape], master: &str) -> std::result::Result<Vec<Shape>, String> {
    let (mut budget, mut out) = (MAX_OUTLINE_ELEMENTS, Vec::new());
    decompose(font, shapes, master, (Affine::IDENTITY, Affine::IDENTITY, false), 0, &mut budget, &mut out)?;
    let mut plain = Vec::with_capacity(out.len());
    for shape in out {
        match if let Shape::Path(path) = &shape { outline_of_pen(path)? } else { None } {
            Some(paths) => plain.extend(paths.into_iter().map(Shape::Path)),
            None => plain.push(shape),
        }
    }
    Ok(plain)
}

/// Adds `shapes` to `out` with every component replaced by its base glyph's shapes in `master`,
/// moved by `affine` (a path under a mirroring transform is reversed, as export decomposition
/// does), stroked with `pen`, and turned round when `reversed`. A component whose base is missing stays a component.
/// Each node and each component takes one from `budget`.
fn decompose(
    font: &Font,
    shapes: &[Shape],
    master: &str,
    (affine, pen, reversed): (Affine, Affine, bool),
    depth: usize,
    budget: &mut usize,
    out: &mut Vec<Shape>,
) -> std::result::Result<(), String> {
    if depth > MAX_COMPONENT_DEPTH {
        return Err(format!("components are nested more than {MAX_COMPONENT_DEPTH} deep, or in a cycle"));
    }
    let too_big = || format!("the outline would have more than {MAX_OUTLINE_ELEMENTS} nodes");
    for shape in shapes {
        match shape {
            Shape::Path(path) => {
                *budget = budget.checked_sub(path.nodes.len()).ok_or_else(too_big)?;
                let mut path = path.clone();
                if depth > 0 {
                    for n in &mut path.nodes {
                        let at = affine * Point::new(n.x, n.y);
                        n.x = at.x;
                        n.y = at.y;
                    }
                    place_stroke(&mut path, pen);
                    if (affine.determinant() < 0.0) != reversed {
                        turn_stroked(&mut path);
                    }
                }
                out.push(Shape::Path(path));
            }
            Shape::Component(c) => {
                *budget = budget.checked_sub(1).ok_or_else(too_big)?;
                match font.glyph(&c.glyph).and_then(|g| g.layer(master)) {
                    Some(base) => {
                        let place = (affine * c.affine(), pen * c.stroke_pen(), reversed != c.is_reversed());
                        decompose(font, &base.shapes, master, place, depth + 1, budget, out)?;
                    }
                    None => {
                        let mut c = c.clone();
                        if depth > 0 {
                            c.transform = Transform::Matrix((affine * c.affine()).as_coeffs());
                            c.info.attrs.reverse_paths = reversed != c.is_reversed();
                            c.info.tidy();
                        }
                        out.push(Shape::Component(c));
                    }
                }
            }
            // A base glyph's images are not part of the composite's outline.
            other if depth == 0 => out.push(other.clone()),
            _ => {}
        }
    }
    Ok(())
}

// ── Export Folder ───────────────────────────────────────────────────────────────────────────────

/// The sub-folder of the destination the files of `resolved` go to (its Export Folder
/// parameter), relative, or `None` for the destination itself. An absolute path, more than
/// [`glyphcraft_fontinfo::MAX_EXPORT_FOLDER_SEGMENTS`] segments or
/// [`glyphcraft_fontinfo::MAX_EXPORT_FOLDER_BYTES`] bytes is refused.
pub fn export_folder(resolved: &Resolved, options: &Options) -> Result<Option<PathBuf>> {
    let _ = options;
    resolved.params.get(EXPORT_FOLDER).map_or(Ok(None), read_folder)
}

/// [`export_folder`] of the variable font of `setting`: its Export Folder parameter, else the
/// font's.
pub fn setting_folder(font: &Font, setting: Option<usize>) -> Result<Option<PathBuf>> {
    let own = setting.and_then(|i| font.instances.get(i)).and_then(|inst| inst.params.get(EXPORT_FOLDER));
    own.or_else(|| font.info.params.get(EXPORT_FOLDER)).map_or(Ok(None), read_folder)
}

/// Reads the value of an Export Folder parameter.
fn read_folder(value: &PValue) -> Result<Option<PathBuf>> {
    let refused = |message: String| EngineError::BadParams { command: EXPORT_FOLDER.into(), message };
    let text = value.as_str().ok_or_else(|| refused("the value must be text".into()))?;
    folder_path(text).map_err(refused)
}

/// Reads an Export Folder value: `/`-separated folder names, `..` climbing out of the
/// destination, `.` and one trailing `/` ignored.
fn folder_path(text: &str) -> std::result::Result<Option<PathBuf>, String> {
    if text.len() > glyphcraft_fontinfo::MAX_EXPORT_FOLDER_BYTES {
        return Err(format!("the value is longer than {} bytes", glyphcraft_fontinfo::MAX_EXPORT_FOLDER_BYTES));
    }
    if text.trim().is_empty() {
        return Ok(None);
    }
    if text.starts_with('/') || text.starts_with('\\') || Path::new(text).is_absolute() {
        return Err(format!("\"{text}\" is an absolute path; give a folder relative to the export destination"));
    }
    let text = text.strip_suffix('/').unwrap_or(text);
    let segments: Vec<&str> = text.split('/').collect();
    if segments.len() > glyphcraft_fontinfo::MAX_EXPORT_FOLDER_SEGMENTS {
        return Err(format!("\"{text}\" has more than {} folder levels", glyphcraft_fontinfo::MAX_EXPORT_FOLDER_SEGMENTS));
    }
    let mut out = PathBuf::new();
    for segment in segments {
        if segment.is_empty() {
            return Err(format!("\"{text}\" has an empty folder name between two slashes"));
        }
        if let Some(c) = segment.chars().find(|c| c.is_control() || matches!(c, '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')) {
            return Err(format!("the folder name \"{segment}\" holds {}, which folder names cannot hold", glyphcraft_model::glyphdata::said(c)));
        }
        if segment != "." {
            out.push(segment);
        }
    }
    Ok(if out.as_os_str().is_empty() { None } else { Some(out) })
}

/// `name` (a `/`-separated path relative to the destination) inside `folder`.
pub fn in_folder(folder: &Path, name: &str) -> String {
    let mut out: Vec<String> = folder.iter().map(|c| c.to_string_lossy().into_owned()).collect();
    out.push(name.to_string());
    out.join("/")
}

/// `font` with an empty `space` at the end when no glyph has U+0020: without one, apps show a box or another font's space between
/// words. In each master it is as wide as the letters when they all have one width, else a quarter of an em. `None` when the font
/// has a space, exported or not, another glyph has the name, or nothing is exported.
pub fn with_space(font: &Font) -> Result<Option<Font>> {
    const SPACE: &str = "space";
    if font.glyph(SPACE).is_some()
        || !font.glyphs.iter().any(|g| g.export && g.name != ".notdef")
        || font.glyphs.iter().any(|g| g.unicodes.contains(&0x20))
        || font.glyphs.len() >= glyphcraft_compile::MAX_FONT_GLYPHS
    {
        return Ok(None);
    }
    let quarter = (f64::from(font.units_per_em) / 4.0).round();
    let one_width = |master: &str| {
        let mut widths = font
            .glyphs
            .iter()
            .filter(|g| g.export && g.name != ".notdef")
            .filter_map(|g| g.layer(master))
            .map(|l| l.width)
            .filter(|w| w.is_finite() && *w > 0.0);
        let first = widths.next()?;
        let mut others = widths.peekable();
        (others.peek().is_some() && others.all(|w| w == first)).then_some(first)
    };
    let widths: Vec<(String, f64)> = font.masters.iter().filter_map(|m| Some((m.id.to_string(), one_width(&m.id)?))).collect();
    let mut out = font.clone();
    out.add_glyph(SPACE, vec![0x20], quarter)?;
    let mut space = out.glyph_mut(SPACE)?;
    for (master, width) in widths {
        if let Some(layer) = space.layer_mut(&master) {
            layer.width = width;
        }
    }
    drop(space);
    Ok(Some(out))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    /// `export.instanceExportFolder`: nested folders, `..` kept, absolute paths refused.
    #[test]
    fn export_folder_values_are_read_as_relative_paths() {
        let path = |t: &str| folder_path(t).unwrap().map(|p| in_folder(&p, "F.ttf"));
        assert_eq!(path("Trial Versions/Webfonts"), Some("Trial Versions/Webfonts/F.ttf".into()));
        assert_eq!(path("../Trial Versions/"), Some("../Trial Versions/F.ttf".into()));
        assert_eq!(path("./web"), Some("web/F.ttf".into()));
        assert_eq!(path(""), None);
        assert_eq!(path("."), None);
        for bad in ["/tmp/x", "\\x", "a//b", "a:b", "C:/fonts"] {
            assert!(folder_path(bad).is_err(), "{bad} is refused");
        }
        assert!(folder_path(&"a/".repeat(40)).is_err(), "too many levels");
        assert!(folder_path(&"a".repeat(2_000)).is_err(), "too long");
    }
}
