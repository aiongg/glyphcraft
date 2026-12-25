//! `font.mergeMasters` (P12.cli.16, .17; `glyphcraft_tables::merge_masters`): a designspace and the
//! compiled TrueType or CFF font of each of its sources made into variable fonts, as fontTools'
//! `varLib` builds them (`compile --master-finder`).
//!
//! Only the designspace is read, not its UFOs. The compiled masters are found as
//! `font.instantiate` with `layoutOnly` finds them ([`super::instance::layout`]): a source that
//! names a font or TTX file is that master, else the `masterFinder` pattern names the file.
//! One font is built for each variable font the designspace lists, or one for the whole
//! designspace. Every font is built before any is moved into place, so a failure writes nothing.

use serde_json::Value;

use super::{CommandSpec, FileParam, always, cmd};
use crate::params::Params;
use crate::{Result, Session};

/// The commands of this module.
pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        "font.mergeMasters",
        "Merge Compiled Masters",
        [],
        None,
        "{input: path, masterFinder?: string, variableFonts?: regex|[string], containers?: [\"plain\"|\"woff\"|\"woff2\"], excludeTables?: [tag], optimizeDeltas?: bool, dropImpliedOncurves?: bool, timestamp?: \"keep\"|\"now\"|int, format?: \"variable\"|\"variable-cff2\", output?: path, outputDir?: path, noClobber?: bool} builds variable fonts from the compiled masters of a designspace: TrueType masters give a variable TrueType font, CFF masters a CFF2 one (.otf), and format refuses masters of the other kind. input is the designspace; its UFOs are not read. Each source's master is the file the source names when that is a font or TTX file, else the file the masterFinder pattern names from the source's file name ({fullname}, {dirname}, {basename}, {stem}, {ext}; default master_ttf_interpolatable/{stem}.ttf; relative paths are relative to the designspace's folder); a source that is a layer has the stem {stem}-{layer}. The default master is copied and gets fvar, avar, gvar and cvar (TrueType) or CFF2 in place of CFF (CFF: outlines, hints and Private DICT blended; post names the glyphs), HVAR, VVAR, MVAR and, from the designspace's rules, GSUB feature variations; GPOS values and anchors and GDEF ligature carets that differ between the masters become variation indices into a store in GDEF; STAT comes from the axis labels, else from the default master, else lists the axes. A glyph or metric varies between the masters that have it, so sparse masters work. TrueType instructions are kept when the masters share them and are left out with a warning otherwise. Refused: outlines that do not match (the message names the glyphs), TrueType mixed with CFF masters, CID-keyed CFF and CFF2 masters, seac glyphs, GPOS or GDEF tables whose lookups, features, glyph classes, mark sets or caret counts differ, and GSUB, BASE or version 1 COLR tables that are not the same in every full master. excludeTables leaves tables out, and the check of those with them. variableFonts picks variable fonts of the designspace by name (default: all). optimizeDeltas false writes every gvar delta. dropImpliedOncurves removes on-curve points halfway between their neighbours at every location (TrueType only). timestamp sets head.modified (default SOURCE_DATE_EPOCH, else now; keep: the default master's). Files are named after the variable font, or <designspace>-VF, in outputDir or beside the designspace; output names one file, whose extension chooses the container when containers does not → {fonts: [{instance, source, format, outlines, masters: [string], warnings, files: [{name, container, bytes, path}]}], warnings}",
        always,
        merge_masters
    )
    .files(const { &[FileParam::read("input"), FileParam::write("output"), FileParam::write("outputDir")] })
    .writes_files()]
}

fn merge_masters(_: &mut Session, params: &Value) -> Result<Value> {
    run(&Params::new("font.mergeMasters", params)?)
}

#[cfg(target_arch = "wasm32")]
fn run(p: &Params<'_>) -> Result<Value> {
    Err(crate::EngineError::Unsupported(format!("reading {} by path in the browser", p.str("input")?)))
}

#[cfg(not(target_arch = "wasm32"))]
use native::run;

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::collections::HashSet;
    use std::path::{Path, PathBuf};

    use glyphcraft_compile::Flavour;
    use glyphcraft_compile::var::{self, VarAxes, avar, featvar, fvar, stat};
    use glyphcraft_compile::woff_metadata::variable_params;
    use glyphcraft_interp::overlay::{Substitutions, overlay_substitutions};
    use glyphcraft_interp::{AxisSpan, Designspace, Location, MAX_OVERLAY_WORK, OverlayRule, RegionBox};
    use glyphcraft_model::{AxisRule, Font};
    use glyphcraft_tables::merge_masters::{MergePlan, RuleRecord, merge_masters};
    use glyphcraft_tables::optimize::{OptimizeOptions, optimize};
    use glyphcraft_tables::sfnt::{SfntFont, Tag, parse_tag};
    use glyphcraft_tables::{TableOrder, WriteOptions};
    use serde_json::{Value, json};

    use super::super::compile::{self, Container, Dest};
    use super::super::compile_select::{VariablePick, variable_picks};
    use super::super::file_io::{self, OutputRequest, Staged, commit, discard, stage};
    use super::super::instance::layout::{DEFAULT_FINDER, designspace_masters, read_designspace, source_dir};
    use super::super::instance::{set_modified, timestamp};
    use crate::params::Params;
    use crate::{EngineError, Result};

    /// How far, in user units, the default source may be from an axis's stated default.
    const SAME_DEFAULT: f64 = 1.0e-3;

    /// What every font of a run is built with.
    struct Options<'a> {
        finder: &'a str,
        exclude: Vec<Tag>,
        optimize_deltas: bool,
        drop_implied: bool,
        /// `head.modified`, in Unix seconds; `None` keeps the default master's.
        stamp: Option<i64>,
        containers: Vec<Container>,
        /// The outlines asked for; `None` takes the masters'.
        format: Option<Flavour>,
    }

    /// One built font.
    struct Built {
        font: SfntFont,
        masters: Vec<String>,
        /// The files the masters were read from.
        read: Vec<PathBuf>,
        warnings: Vec<String>,
    }

    pub(super) fn run(p: &Params<'_>) -> Result<Value> {
        let input = Path::new(p.str("input")?);
        let req = OutputRequest::from_params(p)?;
        if req.in_place {
            return Err(p.bad("a variable font never replaces its designspace: give `output` or `outputDir`"));
        }
        let exclude = p.opt_strings("excludeTables")?.unwrap_or_default();
        let dest = req.output.clone().map_or(Dest::Memory, Dest::File);
        let options = Options {
            finder: p.opt_str("masterFinder")?.unwrap_or(DEFAULT_FINDER),
            exclude: exclude.into_iter().map(parse_tag).collect::<std::result::Result<_, _>>()?,
            optimize_deltas: p.bool_or("optimizeDeltas", true)?,
            drop_implied: p.bool_or("dropImpliedOncurves", false)?,
            stamp: timestamp(p)?,
            containers: compile::containers(p, "containers", &dest)?,
            format: match p.opt_str("format")? {
                None => None,
                Some("variable") => Some(Flavour::TrueType),
                Some("variable-cff2") => Some(Flavour::Cff),
                Some(other) => return Err(p.bad(format!("`format` is variable or variable-cff2, not {other}"))),
            },
        };
        let font = read_designspace(input)?;
        let mut warnings = Vec::new();
        let picks = picks(p, input, &font, &mut warnings)?;
        if req.output.is_some() && picks.len().saturating_mul(options.containers.len()) > 1 {
            return Err(p.bad("`output` names one file, and this run writes several: give `outputDir`"));
        }

        let created = file_io::create_output_dir(&req)?;
        let mut staged: Vec<Staged> = Vec::new();
        let built = write_all(p, input, &req, &font, &picks, &options, &mut staged);
        match built.and_then(|fonts| commit(&staged).map(|()| fonts)) {
            Ok(fonts) => Ok(json!({ "fonts": fonts, "warnings": warnings })),
            Err(e) => {
                discard(&staged);
                file_io::remove_created(&created);
                Err(e)
            }
        }
    }

    /// The variable fonts to build, each with the name of its file: the file name or the name the
    /// designspace gives it, or `<designspace>-VF` when it lists none, as `varLib` names them.
    fn picks(p: &Params<'_>, input: &Path, font: &Font, warnings: &mut Vec<String>) -> Result<Vec<VariablePick>> {
        let whole = format!("{}-VF", input.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default());
        if var::variable_targets(font) == [None] && p.get("variableFonts").is_none() {
            return Ok(vec![VariablePick { setting: None, label: "default".into(), stem: whole }]);
        }
        let mut picks = variable_picks(p, font, warnings)?;
        if picks.is_empty() {
            return Err(p.bad("`variableFonts` picks no variable font of the designspace"));
        }
        for pick in &mut picks {
            let named = pick.setting.and_then(|i| font.instances.get(i)).map(|i| i.params.get(var::names::FILE_NAME).is_some());
            match named {
                None => pick.stem.clone_from(&whole),
                Some(false) => pick.stem = pick.label.replace(['/', '\\', ':'], "-"),
                Some(true) => {
                    for ext in [".ttf", ".otf", ".{ext}"] {
                        if let Some(stem) = pick.stem.strip_suffix(ext) {
                            pick.stem = stem.to_string();
                            break;
                        }
                    }
                }
            }
            if pick.stem.trim_matches(['.', ' ']).is_empty() {
                return Err(p.bad("a variable font of the designspace has no name a file can take"));
            }
        }
        Ok(picks)
    }

    /// Builds each font and stages its files; answers the result entries.
    fn write_all(
        p: &Params<'_>,
        input: &Path,
        req: &OutputRequest,
        font: &Font,
        picks: &[VariablePick],
        options: &Options<'_>,
        staged: &mut Vec<Staged>,
    ) -> Result<Vec<Value>> {
        let dir = req.output_dir.clone().unwrap_or_else(|| source_dir(input).to_path_buf());
        let named = req.output.clone().map_or(Dest::Memory, Dest::File).extension();
        let mut outs: Vec<PathBuf> = Vec::new();
        // The files of the run that must stay: the designspace and every master.
        let mut read: HashSet<PathBuf> = HashSet::from([file_io::resolved(input)]);
        let mut fonts = Vec::with_capacity(picks.len());
        for pick in picks {
            let mut built = build(p, input, font, pick.setting, options)?;
            read.extend(built.read.iter().map(|path| file_io::resolved(path)));
            let extras = compile::web_extras(font, &variable_params(font, pick.setting), &options.containers, &mut built.warnings);
            let (flavour, outlines) = if built.font.get(*b"CFF2").is_some() { (Flavour::Cff, "cff2") } else { (Flavour::TrueType, "truetype") };
            if let (Some(ext), Some(container)) = (named, options.containers.first())
                && ext != container.extension(flavour)
            {
                return Err(p.bad(format!("`output` ends in .{ext}, and this run writes a .{} file", container.extension(flavour))));
            }
            let bytes = glyphcraft_tables::write(&built.font, &WriteOptions { order: TableOrder::Recommended })?;
            let mut files = Vec::with_capacity(options.containers.len());
            for container in &options.containers {
                let out = match &req.output {
                    Some(out) => out.clone(),
                    None => dir.join(format!("{}.{}", pick.stem, container.extension(flavour))),
                };
                if outs.contains(&out) {
                    return Err(p.bad(format!("two variable fonts would both be written to {}", out.display())));
                }
                file_io::check_write(&out)?;
                if req.no_clobber && out.exists() {
                    return Err(EngineError::Io(format!("{} exists and noClobber is set", out.display())));
                }
                let data = container.wrap(&bytes, &extras)?;
                staged.push(stage(&out, &data, staged.len())?);
                let name = out.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                files.push(json!({ "name": name, "container": container.name(), "bytes": data.len(), "path": out.display().to_string() }));
                outs.push(out);
            }
            fonts.push(json!({
                "instance": pick.label, "source": "variable", "format": "variable", "outlines": outlines,
                "masters": built.masters, "warnings": built.warnings, "files": files,
            }));
        }
        // Every master of the run is known now, and nothing is in place yet.
        if let Some(out) = outs.iter().find(|out| read.contains(&file_io::resolved(out))) {
            return Err(p.bad(format!("{} is a file the variable font is built from: choose another output", out.display())));
        }
        Ok(fonts)
    }

    /// The variable font of `setting` (`None`: the whole designspace).
    fn build(p: &Params<'_>, input: &Path, font: &Font, setting: Option<usize>, options: &Options<'_>) -> Result<Built> {
        let bad = |e: glyphcraft_interp::InterpError| p.bad(e.to_string());
        let ds = match setting {
            Some(s) => Designspace::for_setting(font, s),
            None => Designspace::new(font),
        }
        .map_err(bad)?;
        let mut axes = VarAxes::from_designspace(&ds)?;
        if !axes.axes.iter().any(|a| a.min < a.max) {
            return Err(p.bad("the designspace has no axis with a range"));
        }
        check_default(p, font, &ds)?;
        let mut warnings: Vec<String> = ds.warnings().to_vec();
        for (axis, info) in axes.axes.iter_mut().zip(ds.axes()) {
            if let Some(source) = font.axes.get(info.font_axis) {
                axis.translations = var::names::translations(&source.label_names, &mut warnings);
            }
        }
        let (masters, read) = designspace_masters(p, input, font, &ds, options.finder)?;
        let cff = masters.iter().any(|m| m.font.get(*b"glyf").is_none() && m.font.get(*b"CFF ").is_some());
        if options.format.is_some_and(|f| (f == Flavour::Cff) != cff) {
            let (asked, found) = if cff { ("variable", "CFF") } else { ("variable-cff2", "TrueType") };
            return Err(p.bad(format!("`format` {asked} does not go with {found} masters")));
        }
        if cff && options.drop_implied {
            return Err(p.bad("`dropImpliedOncurves` applies to TrueType outlines, and the masters are CFF fonts"));
        }
        let cross_axis = avar::cross_axis_mappings(font, &ds, &mut warnings);
        let named = var::names::with_instance_names(font, &mut warnings);
        let instances = fvar::named_instances(&named, &ds, &mut warnings)?;
        // The labels a designspace states win over the default master's own table.
        let default = masters.iter().find(|m| m.location.iter().all(|v| *v == 0.0));
        let labelled = !font.info.location_labels.is_empty() || font.axes.iter().any(|a| !a.labels.is_empty());
        let stat = if labelled || default.is_none_or(|m| m.font.get(*b"STAT").is_none()) { stat::stat_input(&named, &ds)? } else { None };
        warnings.extend(stat.iter().flat_map(|s| s.warnings.iter().cloned()));
        let rules = rules(p, font, &ds, &mut warnings)?;
        let features = if rules.is_empty() { Vec::new() } else { featvar::feature_tags(font, &mut warnings) };
        let merged = merge_masters(
            &masters,
            &MergePlan {
                axes: &axes,
                cross_axis: &cross_axis,
                instances: &instances,
                stat: stat.as_ref(),
                rules: &rules,
                rule_features: &features,
                optimize_deltas: options.optimize_deltas,
                exclude: &options.exclude,
            },
        )?;
        warnings.extend(merged.warnings);
        let mut made = merged.font;
        if options.drop_implied {
            let only = OptimizeOptions { desubroutinize: false, gvar: None, drop_implied_oncurves: true, ..OptimizeOptions::speed() };
            let result = optimize(&made, &only)?;
            made = result.font;
            warnings.extend(result.notes);
        }
        if let Some(t) = options.stamp {
            set_modified(&mut made, t);
        }
        Ok(Built { font: made, masters: masters.into_iter().map(|m| m.name).collect(), read, warnings })
    }

    /// Refuses a designspace without a source at the default its axes state: the reader then takes
    /// another source as the default, which would move the axes' default.
    fn check_default(p: &Params<'_>, font: &Font, ds: &Designspace) -> Result<()> {
        if ds.setting().is_some() {
            return Ok(());
        }
        for a in ds.axes() {
            let stated = font.axes.get(a.font_axis).and_then(|x| x.range).map(|r| r.default);
            if let Some(stated) = stated.filter(|d| (d - a.external.default).abs() > SAME_DEFAULT) {
                return Err(p.bad(format!("no source is at the default location: the axis {} has the default {stated}", a.name)));
            }
        }
        Ok(())
    }

    /// The designspace's `<rules>`, overlaid so that one record holds at each place.
    fn rules(p: &Params<'_>, font: &Font, ds: &Designspace, warnings: &mut Vec<String>) -> Result<Vec<RuleRecord>> {
        let Some(doc) = glyphcraft_interp::doc_rules::document_rules(font) else { return Ok(Vec::new()) };
        if doc.truncated {
            warnings.push(glyphcraft_interp::doc_rules::cut_note());
        }
        let mut list: Vec<OverlayRule<Substitutions>> = Vec::with_capacity(doc.rules.len());
        for rule in doc.rules {
            let boxes = rule.sets.iter().filter_map(|set| region(p, font, ds, set).transpose()).collect::<Result<Vec<_>>>()?;
            if !boxes.is_empty() && !rule.subs.is_empty() {
                list.push(OverlayRule { boxes, payload: rule.subs });
            }
        }
        let records = overlay_substitutions(&list, MAX_OVERLAY_WORK).map_err(|e| p.bad(e.to_string()))?;
        Ok(records
            .into_iter()
            .map(|r| RuleRecord { conditions: r.region.0.iter().map(|s| (s.axis, s.min, s.max)).collect(), substitutions: r.payloads })
            .collect())
    }

    /// Where the condition set `set` (one range of design values per axis of the font) holds, in
    /// normalized coordinates. `None` when it does not hold at the value `ds` keeps an axis at that
    /// it leaves out. An axis the set covers whole is not part of the region.
    fn region(p: &Params<'_>, font: &Font, ds: &Designspace, set: &[AxisRule]) -> Result<Option<RegionBox>> {
        let origin = ds.origin().and_then(|m| font.masters.get(m.index));
        for (i, r) in set.iter().enumerate().filter(|(i, _)| !ds.axes().iter().any(|a| a.font_axis == *i)) {
            let at = origin.map_or(0.0, |m| glyphcraft_model::axes::design_value(&m.location, i));
            if r.min.is_some_and(|min| at < min) || r.max.is_some_and(|max| at > max) {
                return Ok(None);
            }
        }
        let center = Location(ds.axes().iter().map(|a| a.internal.default).collect());
        let mut spans = Vec::new();
        for (i, axis) in ds.axes().iter().enumerate() {
            let rule = set.get(axis.font_axis).copied().unwrap_or_default();
            if axis.external.minimum >= axis.external.maximum {
                continue;
            }
            let normalized = |v: Option<f64>| -> Result<Option<f64>> {
                let Some(v) = v else { return Ok(None) };
                let mut at = center.clone();
                if let Some(slot) = at.0.get_mut(i) {
                    *slot = v;
                }
                let n = ds.to_normalized(&at).map_err(|e| p.bad(format!("a rule of the designspace: {e}")))?;
                Ok(n.0.get(i).map(|n| n.clamp(-1.0, 1.0)))
            };
            let (mut low, mut high) = (normalized(rule.min)?, normalized(rule.max)?);
            // Design values that fall as the user's rise turn the range around.
            if axis.internal.minimum > axis.internal.maximum {
                std::mem::swap(&mut low, &mut high);
            }
            let (min, max) = (low.unwrap_or(-1.0), high.unwrap_or(1.0));
            if min > max {
                return Err(p.bad(format!("a rule of the designspace has its minimum above its maximum on the axis {}", axis.name)));
            }
            if (min, max) != (-1.0, 1.0) {
                spans.push(AxisSpan { axis: i, min, max });
            }
        }
        Ok(Some(RegionBox(spans)))
    }
}
