//! `glyphcraft-cli oracle`.

use super::Subcommand;
use crate::io::{Failure, Outcome, out, usage, warn};
use serde_json::json;

pub const SUBCOMMAND: Subcommand = Subcommand {
    name: "oracle",
    summary: "Compare compiled fonts with a reference compiler (development aid)",
    usage: USAGE,
    options: &[],
    actions: &[],
    run: oracle,
};

/// The option spellings of `oracle`, which reads its own arguments.
pub const SPELLINGS: &[&str] = &[
    "--corpus",
    "--against",
    "--format",
    "--reference-bin",
    "--output-dir",
    "--match",
    "--timestamp",
    "--timeout",
    "--differences",
    "--json",
    "--variable",
    "--instances",
    "--mode",
    "--config",
    "--gftools-bin",
    "--rebuild",
    "--cache",
    "--off-by-one-budget",
    "--expect-hash",
    "--production-names",
    "--no-production-names",
    "--keep-overlaps",
    "--remove-overlaps",
    "--keep-direction",
    "--unwrap-extensions",
    "--no-unwrap-extensions",
    "--report",
    "--html-only",
    "--filter-param",
];

/// Those of them that take a value ([`crate::args::own_args`]).
pub const VALUED: &[&str] = &[
    "--corpus",
    "--against",
    "--format",
    "--reference-bin",
    "--output-dir",
    "--match",
    "--timestamp",
    "--timeout",
    "--differences",
    "--mode",
    "--config",
    "--gftools-bin",
    "--rebuild",
    "--cache",
    "--off-by-one-budget",
    "--expect-hash",
    "--report",
    "--filter-param",
];

/// A temporary folder, removed when the run ends, however it ends.
struct Scratch(std::path::PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const USAGE: &str = "\
  glyphcraft-cli oracle (SOURCE... | --corpus [DIR]) [--against fontc|fontmake] [--format ttf|otf]
                      [--reference-bin PATH] [--output-dir DIR] [--timestamp SECS] [--timeout SECS]
                      [--differences N] [--match TEXT] [--variable | --instances] [--json]
      Development aid: compile each source with GlyphCraft and with a reference compiler (fontc
      for .ttf, fontmake for .otf), read both fonts back and report per table whether they are
      identical, equivalent, allowed or different. Against fontc a .glyphs source with several
      masters is compared by its variable font at the default location. --corpus runs over the comparison set in DIR
      (default ./corpus). Exit status 1 when a table differs or a build fails.
      --variable compares the variable fonts of sources with two masters or more (fontc or
      fontmake): outlines, advances, MVAR, GSUB feature variations, GPOS kerning and marks at the
      masters, virtual masters, instances and midpoints between masters; fvar, avar and STAT as
      structures; with --format otf, CFF2 variable fonts against fontmake's -o variable-cff2.
      --instances compares each exported static instance with fontmake's (-i) by the
      static comparison. In both, a font GlyphCraft does not build yet counts as not built and
      does not set the exit status; sources that cannot be read set it to 5, or to 3 when none can.

      Builds:
      --mode gftools builds the reference through gftools' builder with a gftools configuration
      (--config FILE, else config.yaml beside each source; --gftools-bin PATH or
      GLYPHCRAFT_GFTOOLS finds gftools); --mode default (the default) runs the compiler itself.
      --keep-overlaps / --remove-overlaps: static fonts keep or lose their overlaps on both sides
      (default: as the reference compiler does; fontc never removes them). --keep-direction
      keeps contour direction on both sides. --no-production-names keeps the source's glyph
      names on both sides; --production-names (the default) uses production names.
      Kept builds (static comparison):
      --cache DIR keeps each source's builds in DIR and reuses a reference build made with the
      same settings from the same source files. --rebuild both|ours|reference|none says which
      builds to make again; the others are reused from --cache or --output-dir as found.
      --expect-hash SHA256 (one source): when GlyphCraft's font has this SHA-256, nothing is
      compared and the report says unchanged (exit status 0); the hash is always in the JSON
      report and, with a kept folder, in glyphcraft.sha256.
      Comparison:
      --off-by-one-budget PERCENT lets that share of the reference's outline points differ by
      up to one unit without counting (default 0). Extension lookup wrappers are removed before
      comparing (--unwrap-extensions, the default); --no-unwrap-extensions compares them.
      --filter-param STRING (static comparison, .glyphs sources, fontmake): both sides build a
      copy of each source with STRING added as a font-level Filter parameter
      (`Transformations;OffsetX:10`), GlyphCraft through its export step, fontmake through ufo2ft.
      Reports:
      --report json|html writes oracle-report.json (and for html oracle-report.html) to
      --output-dir, else --cache. --html-only renders oracle-report.html again from the
      oracle-report.json there, without running anything.
";

/// `font`'s variable font with the master `origin` at its default, where fontc's has it: fontc
/// takes the master that the words all master names share name, GlyphCraft the first.
fn variable_at(
    font: &glyphcraft_engine::model::Font,
    origin: &str,
    options: &glyphcraft_engine::compile::Options,
) -> Result<glyphcraft_engine::compile::Compiled, glyphcraft_engine::compile::CompileError> {
    use glyphcraft_engine::compile::var;
    use glyphcraft_engine::model::{axes, plist};
    let mut font = font.clone();
    std::sync::Arc::make_mut(&mut font.info).params.set(axes::ORIGIN, plist::Value::String(plist::Str::new(origin)));
    let setting = var::variable_targets(&font).first().copied().flatten();
    var::compile_variable(&font, setting, options, &var::VariableOptions::default()).map(|v| v.compiled)
}

fn oracle(args: &[String]) -> Outcome {
    use glyphcraft_oracle::{Flavour, Oracle, OursError, Settings};
    use std::path::{Path, PathBuf};

    let mut sources: Vec<String> = Vec::new();
    let mut corpus: Option<PathBuf> = None;
    let (mut against, mut flavour) = (None, None);
    let (mut tool, mut keep, mut filter) = (None, None, None);
    let mut timestamp = glyphcraft_oracle::DEFAULT_TIMESTAMP;
    let mut timeout = glyphcraft_oracle::DEFAULT_TIMEOUT;
    let mut shown = glyphcraft_oracle::DEFAULT_SHOWN;
    let mut as_json = false;
    let (mut variable, mut instances) = (false, false);
    let mut options = glyphcraft_oracle::RunOptions::default();
    let (mut mode, mut gftools_bin, mut cache, mut rebuild) = (None, None, None, None);
    let (mut report, mut html_only) = (None, false);
    let mut filter_param: Option<String> = None;
    let (mut production, mut overlaps, mut unwrap): (Option<bool>, Option<bool>, Option<bool>) = (None, None, None);
    let mut it = args.iter().peekable();
    let number = |opt: &str, v: Option<&String>, max: u64| -> Result<u64, Failure> {
        let v = v.ok_or_else(|| usage(format!("{opt} needs a number")))?;
        v.parse::<u64>().ok().filter(|n| *n <= max).ok_or_else(|| usage(format!("{opt} must be a whole number up to {max}, got `{v}`")))
    };
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--corpus" => corpus = Some(PathBuf::from(it.next_if(|n| !n.starts_with("--")).map(String::as_str).unwrap_or("corpus"))),
            "--against" => {
                let v = it.next().ok_or_else(|| usage("--against needs fontc or fontmake"))?;
                against = Some(Oracle::parse(v).ok_or_else(|| usage(format!("--against must be fontc or fontmake, got `{v}`")))?);
            }
            "--format" => {
                let v = it.next().ok_or_else(|| usage("--format needs ttf or otf"))?;
                flavour = Some(Flavour::parse(v).ok_or_else(|| usage(format!("--format must be ttf or otf, got `{v}`")))?);
            }
            "--reference-bin" => tool = Some(PathBuf::from(it.next().ok_or_else(|| usage("--reference-bin needs a path"))?)),
            "--output-dir" => keep = Some(PathBuf::from(it.next().ok_or_else(|| usage("--output-dir needs a folder"))?)),
            "--match" => filter = Some(it.next().ok_or_else(|| usage("--match needs a text"))?.clone()),
            // Years 1970 to 9999, which the head table and SOURCE_DATE_EPOCH both hold.
            "--timestamp" => timestamp = number("--timestamp", it.next(), 253_402_300_799)? as i64,
            "--timeout" => timeout = std::time::Duration::from_secs(number("--timeout", it.next(), 86_400)?.max(1)),
            "--differences" => shown = number("--differences", it.next(), 10_000)? as usize,
            "--json" => as_json = true,
            "--variable" => variable = true,
            "--instances" => instances = true,
            "--mode" => {
                let v = it.next().ok_or_else(|| usage("--mode needs default or gftools"))?;
                mode = Some(glyphcraft_oracle::Mode::parse(v).ok_or_else(|| usage(format!("--mode must be default or gftools, got `{v}`")))?);
            }
            "--config" => options.config = Some(PathBuf::from(it.next().ok_or_else(|| usage("--config needs a gftools configuration file"))?)),
            "--gftools-bin" => gftools_bin = Some(PathBuf::from(it.next().ok_or_else(|| usage("--gftools-bin needs a path"))?)),
            "--rebuild" => {
                let v = it.next().ok_or_else(|| usage("--rebuild needs both, ours, reference or none"))?;
                rebuild = Some(
                    glyphcraft_oracle::Rebuild::parse(v)
                        .ok_or_else(|| usage(format!("--rebuild must be both, ours, reference or none, got `{v}`")))?,
                );
            }
            "--cache" => cache = Some(PathBuf::from(it.next().ok_or_else(|| usage("--cache needs a folder"))?)),
            "--off-by-one-budget" => {
                let v = it.next().ok_or_else(|| usage("--off-by-one-budget needs a percentage"))?;
                options.off_by_one_budget = v
                    .parse::<f64>()
                    .ok()
                    .filter(|n| n.is_finite() && (0.0..=glyphcraft_oracle::compare::MAX_OFF_BY_ONE_BUDGET).contains(n))
                    .ok_or_else(|| usage(format!("--off-by-one-budget must be a percentage from 0 to 100, got `{v}`")))?;
            }
            "--expect-hash" => {
                let v = it.next().ok_or_else(|| usage("--expect-hash needs a SHA-256 in hex"))?;
                if v.len() != 64 || !v.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return Err(usage(format!("--expect-hash must be a SHA-256 of 64 hex digits, got `{v}`")));
                }
                options.expect_hash = Some(v.to_ascii_lowercase());
            }
            "--production-names" | "--no-production-names" => {
                let on = arg == "--production-names";
                if production.is_some_and(|p| p != on) {
                    return Err(usage("--production-names and --no-production-names contradict each other; give one"));
                }
                production = Some(on);
            }
            "--keep-overlaps" | "--remove-overlaps" => {
                let remove = arg == "--remove-overlaps";
                if overlaps.is_some_and(|o| o != remove) {
                    return Err(usage("--keep-overlaps and --remove-overlaps contradict each other; give one"));
                }
                overlaps = Some(remove);
            }
            "--keep-direction" => options.keep_direction = true,
            "--unwrap-extensions" | "--no-unwrap-extensions" => {
                let on = arg == "--unwrap-extensions";
                if unwrap.is_some_and(|u| u != on) {
                    return Err(usage("--unwrap-extensions and --no-unwrap-extensions contradict each other; give one"));
                }
                unwrap = Some(on);
            }
            "--report" => {
                let v = it.next().ok_or_else(|| usage("--report needs json or html"))?;
                report = Some(glyphcraft_oracle::report::Report::parse(v).ok_or_else(|| usage(format!("--report must be json or html, got `{v}`")))?);
            }
            "--html-only" => html_only = true,
            "--filter-param" => filter_param = Some(it.next().ok_or_else(|| usage("--filter-param needs a filter string"))?.clone()),
            other if other.len() > 1 && other.starts_with('-') => return Err(usage(format!("unknown oracle option `{other}`"))),
            source => sources.push(source.to_string()),
        }
    }
    // The folder the report files go to: --output-dir, else the cache.
    let report_dir = keep.clone().or_else(|| cache.clone());
    if html_only {
        if report.is_some_and(|r| r != glyphcraft_oracle::report::Report::Html) {
            return Err(usage("--html-only renders the html report; leave out --report json"));
        }
        if !sources.is_empty() || corpus.is_some() {
            return Err(usage("--html-only runs nothing; leave out the sources and --corpus"));
        }
        let Some(dir) = &report_dir else { return Err(usage("--html-only needs --output-dir (or --cache), the folder of oracle-report.json")) };
        let doc = glyphcraft_oracle::report::read(dir).map_err(Failure::Input)?;
        let path = glyphcraft_oracle::report::write_html(dir, &doc).map_err(Failure::Failed)?;
        if !as_json {
            out(&format!("wrote {}", path.display()))?;
        }
        return Ok(());
    }
    if report.is_some() && report_dir.is_none() {
        return Err(usage("--report needs --output-dir (or --cache), the folder the report files go to"));
    }
    if variable && instances {
        return Err(usage("--variable and --instances are separate runs; give one"));
    }
    let mode = match (mode, &options.config) {
        (Some(glyphcraft_oracle::Mode::Default), Some(_)) => return Err(usage("--config is the gftools configuration; it needs --mode gftools")),
        (Some(m), _) => m,
        // A configuration says how to build: gftools mode.
        (None, Some(_)) => glyphcraft_oracle::Mode::Gftools,
        (None, None) => glyphcraft_oracle::Mode::Default,
    };
    options.mode = mode;
    let gftools = mode == glyphcraft_oracle::Mode::Gftools;
    if gftools_bin.is_some() && !gftools {
        return Err(usage("--gftools-bin is for --mode gftools"));
    }
    if variable || instances {
        let static_only = [
            (gftools, "--mode gftools"),
            (rebuild.is_some(), "--rebuild"),
            (cache.is_some(), "--cache"),
            (options.expect_hash.is_some(), "--expect-hash"),
        ];
        if let Some((_, name)) = static_only.iter().find(|(given, _)| *given) {
            return Err(usage(format!("{name} applies to the static comparison; leave out --variable and --instances")));
        }
    }
    if gftools && flavour == Some(Flavour::Cff) {
        return Err(usage("--mode gftools compares TrueType fonts; leave out --format otf"));
    }
    let rebuild = rebuild.unwrap_or_default();
    if rebuild != glyphcraft_oracle::Rebuild::Both && keep.is_none() && cache.is_none() {
        return Err(usage("--rebuild reuses builds kept by an earlier run; give --cache or --output-dir"));
    }
    options.rebuild = rebuild;
    options.cached = cache.is_some();
    options.no_production_names = production == Some(false);
    options.remove_overlaps = overlaps;
    options.extensions = unwrap == Some(false);
    if instances && flavour == Some(Flavour::Cff) {
        return Err(usage("--instances compares TrueType fonts; leave out --format otf"));
    }
    if variable && flavour == Some(Flavour::Cff) && against == Some(Oracle::Fontc) {
        return Err(usage("fontc builds no CFF2 font; --variable --format otf compares with fontmake"));
    }
    if filter_param.is_some() && (variable || instances || gftools) {
        return Err(usage("--filter-param applies to the plain static comparison; leave out --variable, --instances and --mode gftools"));
    }
    let flavour = flavour.unwrap_or(Flavour::TrueType);
    let against = against.unwrap_or(if flavour == Flavour::Cff || instances || filter_param.is_some() { Oracle::Fontmake } else { Oracle::Fontc });
    if instances && against != Oracle::Fontmake {
        return Err(usage("--instances compares with fontmake; fontc builds no static instance between masters"));
    }
    if !against.builds(flavour) {
        return Err(usage(format!("{} cannot build .{} fonts; use --against fontmake", against.name(), flavour.extension())));
    }
    if filter_param.is_some() && against != Oracle::Fontmake {
        return Err(usage("fontc runs no ufo2ft filters; compare --filter-param with --against fontmake"));
    }
    if overlaps == Some(true) && against == Oracle::Fontc {
        return Err(usage("fontc does not remove overlaps; compare with --against fontmake, or leave out --remove-overlaps"));
    }
    // (path, label) pairs.
    let mut jobs: Vec<(PathBuf, String)> = sources.iter().map(|s| (PathBuf::from(s), s.clone())).collect();
    if let Some(dir) = &corpus {
        let found = glyphcraft_oracle::corpus::discover(dir).map_err(Failure::Input)?;
        jobs.extend(found.into_iter().map(|p| {
            let label = p.strip_prefix(dir).unwrap_or(&p).to_string_lossy().into_owned();
            (p, label)
        }));
    }
    if let Some(f) = &filter {
        jobs.retain(|(_, label)| label.contains(f.as_str()));
    }
    // With --filter-param each source is compared from a copy that has the parameter.
    let scratch = Scratch(std::env::temp_dir().join(format!("glyphcraft-oracle-filter-{}", std::process::id())));
    if let Some(value) = &filter_param {
        let mut copies = Vec::with_capacity(jobs.len());
        for (i, (path, label)) in jobs.iter().enumerate() {
            let copy = glyphcraft_oracle::filter_param::write_copy(path, value, &scratch.0.join(i.to_string())).map_err(Failure::Input)?;
            copies.push((copy, label.clone()));
        }
        jobs = copies;
    }
    if jobs.is_empty() {
        return Err(usage("oracle needs SOURCE... or --corpus (and --match must leave something)"));
    }
    if options.expect_hash.is_some() && jobs.len() > 1 {
        return Err(usage("--expect-hash is the hash of one source's font; give one source"));
    }
    for (path, _) in &jobs {
        if !path.exists() {
            return Err(Failure::Input(format!("{}: no such file or folder", path.display())));
        }
    }
    if gftools {
        let Some(found) = glyphcraft_oracle::gftools::locate(gftools_bin.as_deref()) else {
            return Err(Failure::Failed(format!(
                "gftools not found ({}, put it on PATH, set {} or pass --gftools-bin); nothing was compared",
                glyphcraft_oracle::gftools::INSTALL_HINT,
                glyphcraft_oracle::gftools::ENV_VAR
            )));
        };
        options.gftools = Some(found);
        if let Some(c) = &options.config
            && !c.is_file()
        {
            return Err(Failure::Input(format!("{}: no such gftools configuration", c.display())));
        }
    }
    // In gftools mode against fontmake, the builder runs its own fontmake.
    let tool =
        if gftools && against == Oracle::Fontmake { options.gftools.clone() } else { glyphcraft_oracle::tools::locate(against, tool.as_deref()) };
    let Some(tool) = tool else {
        return Err(Failure::Failed(format!(
            "{} not found ({}, put it on PATH, set {} or pass --reference-bin); nothing was compared",
            against.name(),
            against.install_hint(),
            against.env_var()
        )));
    };
    let build = glyphcraft_oracle::versions::describe(against, &tool);
    if !as_json {
        out(&format!("reference: {}", build.label()))?;
    }
    for w in &build.warnings {
        warn(w);
    }
    let allow = glyphcraft_oracle::AllowList::builtin().map_err(Failure::Failed)?;
    let keep_dir = cache.clone().or(keep);
    let settings = Settings { oracle: against, flavour, tool, timestamp, timeout, keep: keep_dir, shown, allow, options };
    let files = report.zip(report_dir);
    if variable || instances {
        return varrun::run(&jobs, &settings, &build, instances, as_json, files.as_ref());
    }

    let ours = |path: &Path| -> Result<glyphcraft_oracle::Ours, OursError> {
        let built = glyphcraft_engine::guard::catch_panic(|| -> Result<Result<glyphcraft_oracle::Ours, OursError>, String> {
            let (font, warnings) = glyphcraft_engine::io::open(path, None).map_err(|e| e.to_string())?;
            let font = with_names(font, &settings);
            // The static comparison builds one master. For a .glyphs source the reference
            // compilers take the variable font origin as the default: compile that master, so both
            // sides build the same one. Otherwise the first master (a designspace's first source).
            let glyphs = matches!(
                glyphcraft_oracle::tools::SourceKind::of(path),
                Some(glyphcraft_oracle::tools::SourceKind::Glyphs | glyphcraft_oracle::tools::SourceKind::GlyphsPackage)
            );
            let origin = glyphcraft_engine::model::axes::reference_origin(&font).filter(|_| glyphs);
            let master = match origin {
                Some(m) => m,
                None => font.default_master().map_err(|e| e.to_string())?,
            }
            .clone();
            let mut warnings = warnings;
            if font.masters.first().is_some_and(|first| first.id != master.id) {
                warnings.push(format!("compiled master `{}`, the variable font origin, instead of the first", font.master_label(&master)));
            }
            let hint = glyphcraft_oracle::Hint { family: font.family_name.clone(), style: font.master_name(&master).to_string() };
            // The export's PreFilter and Filter parameters, which fontmake runs through ufo2ft.
            let font = if filter_param.is_some() {
                glyphcraft_engine::filtered_master(&font, &master.id, &mut warnings).map_err(|e| e.to_string())?
            } else {
                font
            };
            let options = compile_options(path, &settings, settings.removes_overlaps());
            // fontc builds the variable font of a .glyphs source with several masters: compare
            // GlyphCraft's at the same default location.
            if against == Oracle::Fontc && glyphs && font.masters.len() > 1 {
                match variable_at(&font, &master.id, &options) {
                    Ok(compiled) => {
                        warnings.extend(compiled.warnings);
                        return Ok(Ok(glyphcraft_oracle::Ours { bytes: compiled.bytes, warnings, hint }));
                    }
                    Err(e) => {
                        warnings.push(format!("compiled master `{}` alone, as the variable font cannot be built: {e}", font.master_label(&master)))
                    }
                }
            }
            let target = glyphcraft_engine::model::Target::Master(master.id.clone());
            let outlines = match flavour {
                Flavour::TrueType => glyphcraft_engine::compile::Flavour::TrueType,
                Flavour::Cff => glyphcraft_engine::compile::Flavour::Cff,
            };
            let compiled = glyphcraft_engine::compile::compile(&font, &target, outlines, &options).map_err(|e| e.to_string())?;
            warnings.extend(compiled.warnings);
            Ok(Ok(glyphcraft_oracle::Ours { bytes: compiled.bytes, warnings, hint }))
        });
        match built {
            Ok(Ok(result)) => result,
            Ok(Err(e)) => Err(OursError::Failed(e)),
            Err(panic) => Err(OursError::Failed(format!("internal error: {panic}"))),
        }
    };

    let mut reports = Vec::with_capacity(jobs.len());
    for (path, label) in &jobs {
        let report = glyphcraft_oracle::check(path, label, &settings, || ours(path));
        if !as_json {
            out(glyphcraft_oracle::render(&report).trim_end())?;
        }
        reports.push(report);
    }
    let summary = glyphcraft_oracle::summarise(&reports);
    let doc = json!({ "tool": build, "sources": reports, "summary": summary });
    if as_json {
        out(&serde_json::to_string_pretty(&doc).map_err(|e| Failure::Failed(e.to_string()))?)?;
    } else if reports.len() > 1 {
        out("")?;
        out(glyphcraft_oracle::render_summary(&summary).trim_end())?;
    }
    write_report(files.as_ref(), &doc, as_json)?;
    use glyphcraft_oracle::Outcome;
    let differing = reports.iter().filter(|r| r.has_differences() || !matches!(r.outcome, Outcome::Compared | Outcome::Unchanged)).count();
    if differing > 0 { Err(Failure::Found(format!("{differing} of {} sources differ or did not build", reports.len()))) } else { Ok(()) }
}

/// The compile options of GlyphCraft's side: the comparison's timestamp, overlaps removed as
/// `remove_overlap` says, contours kept in their direction when the run asks, overlapping components left as the reference
/// compilers write them.
fn compile_options(path: &std::path::Path, settings: &glyphcraft_oracle::Settings, remove_overlap: bool) -> glyphcraft_engine::compile::Options {
    glyphcraft_engine::compile::Options {
        timestamp: settings.timestamp,
        remove_overlap,
        keep_direction: settings.options.keep_direction,
        feature_dir: glyphcraft_engine::io::feature_dir(path),
        components: glyphcraft_engine::compile::components_opt::ComponentOptions { leave_overlapping: true, ..Default::default() },
        ..Default::default()
    }
}

/// `font` with production names turned off when the run keeps the source's names.
fn with_names(mut font: glyphcraft_engine::model::Font, settings: &glyphcraft_oracle::Settings) -> glyphcraft_engine::model::Font {
    use glyphcraft_engine::model::{DONT_USE_PRODUCTION_NAMES, plist};
    if settings.options.no_production_names {
        std::sync::Arc::make_mut(&mut font.info).params.set(DONT_USE_PRODUCTION_NAMES, plist::Value::Bool(true));
    }
    font
}

/// Writes the report files `--report` asks for.
fn write_report(files: Option<&(glyphcraft_oracle::report::Report, std::path::PathBuf)>, doc: &serde_json::Value, as_json: bool) -> Outcome {
    let Some((report, dir)) = files else { return Ok(()) };
    let written = glyphcraft_oracle::report::write(dir, doc, *report).map_err(Failure::Failed)?;
    if !as_json {
        for path in written {
            out(&format!("wrote {}", path.display()))?;
        }
    }
    Ok(())
}

/// `--variable` and `--instances` (M9.10).
mod varrun {
    use crate::io::{Failure, Outcome, out, warn};
    use glyphcraft_engine::compile::{self, CompileError};
    use glyphcraft_engine::interp::{Designspace, GlyphSources, InterpError, Location};
    use glyphcraft_engine::model::{Font, Target};
    use glyphcraft_oracle::variable::{self, InstanceJob, Space};
    use glyphcraft_oracle::{Hint, Ours, OursError, Settings, SourceReport};
    use serde_json::json;
    use std::path::{Path, PathBuf};

    fn guarded<T>(f: impl FnOnce() -> Result<T, OursError>) -> Result<T, OursError> {
        match glyphcraft_engine::guard::catch_panic(f) {
            Ok(r) => r,
            Err(panic) => Err(OursError::Failed(format!("internal error: {panic}"))),
        }
    }

    /// The designspace of the variable font GlyphCraft builds first, in user coordinates.
    fn space_of(font: &Font, setting: Option<usize>) -> Result<Space, InterpError> {
        let ds = match setting {
            Some(s) => Designspace::for_setting(font, s)?,
            None => Designspace::new(font)?,
        };
        let axes = ds
            .axes()
            .iter()
            .map(|a| variable::Axis { tag: a.tag.clone(), minimum: a.external.minimum, default: a.external.default, maximum: a.external.maximum })
            .collect();
        let masters = ds.masters().iter().filter_map(|m| Some((m.name.clone(), ds.to_external(&m.location).ok()?.0))).collect();
        let virtual_masters = ds.virtual_masters().iter().filter_map(|m| Some((m.name.clone(), ds.to_external(&m.location).ok()?.0))).collect();
        let instances = ds
            .named_instances(font)
            .into_iter()
            .filter_map(|i| {
                let name = font.instances.get(i)?.name.clone();
                Some((name, ds.to_external(&ds.instance_location(font, i).ok()?).ok()?.0))
            })
            .collect();
        let mut layers: Vec<Location> = Vec::new();
        for g in font.glyphs.iter() {
            for s in GlyphSources::of(font, &ds, &g.name)?.main.into_iter().filter(|s| !s.is_master) {
                if !layers.contains(&s.location) {
                    layers.push(s.location);
                }
            }
        }
        let intermediate = layers.iter().filter_map(|l| Some(ds.to_external(l).ok()?.0)).collect();
        Ok(Space { axes, masters, virtual_masters, instances, intermediate })
    }

    fn options(path: &Path, settings: &Settings, remove_overlap: bool) -> compile::Options {
        super::compile_options(path, settings, remove_overlap)
    }

    fn unsupported(what: &str, hint: Hint) -> OursError {
        OursError::Unsupported { message: format!("{what}: not built yet"), hint }
    }

    fn variable_font(font: &Font, setting: Option<usize>, path: &Path, settings: &Settings, warnings: &[String]) -> Result<Ours, OursError> {
        guarded(|| {
            let hint = Hint { family: font.family_name.clone(), style: String::new() };
            let flavour =
                if settings.flavour == glyphcraft_oracle::Flavour::Cff { compile::var::VarFlavour::Cff2 } else { compile::var::VarFlavour::TrueType };
            let var_options = compile::var::VariableOptions { flavour, ..Default::default() };
            match compile::var::compile_variable(font, setting, &options(path, settings, false), &var_options) {
                Ok(v) => {
                    let mut all = warnings.to_vec();
                    all.extend(v.compiled.warnings);
                    Ok(Ours { bytes: v.compiled.bytes, warnings: all, hint: Hint { family: font.family_name.clone(), style: v.file_stem } })
                }
                Err(CompileError::NotYetImplemented(what) | CompileError::Interp(InterpError::NotYetImplemented(what))) => {
                    Err(unsupported(what, hint))
                }
                Err(e) => Err(OursError::Failed(e.to_string())),
            }
        })
    }

    fn instance_font(font: &Font, index: usize, path: &Path, settings: &Settings) -> Result<Ours, OursError> {
        guarded(|| {
            let name = font.instances.get(index).map(|i| i.name.clone()).unwrap_or_default();
            let hint = Hint { family: font.family_name.clone(), style: name };
            let options = options(path, settings, settings.removes_overlaps());
            let tt = compile::Flavour::TrueType;
            let ours = |c: compile::Compiled| Ours { bytes: c.bytes, warnings: c.warnings, hint: hint.clone() };
            match compile::compile(font, &Target::Instance(index), tt, &options) {
                Ok(c) => Ok(ours(c)),
                Err(CompileError::Interp(InterpError::NotYetImplemented(what))) => Err(unsupported(what, hint.clone())),
                Err(CompileError::NotYetImplemented(what)) => Err(unsupported(what, hint.clone())),
                Err(e) => Err(OursError::Failed(e.to_string())),
            }
        })
    }

    pub(super) fn run(
        jobs: &[(PathBuf, String)],
        settings: &Settings,
        build: &glyphcraft_oracle::versions::Tool,
        instances: bool,
        as_json: bool,
        files: Option<&(glyphcraft_oracle::report::Report, PathBuf)>,
    ) -> Outcome {
        let mut reports: Vec<SourceReport> = Vec::new();
        let mut skipped: Vec<String> = Vec::new();
        let mut unreadable: Vec<String> = Vec::new();
        // A source that cannot be read is a line of the report, or a warning beside a JSON one.
        let cannot_read = |label: &str, why: &str| {
            let line = format!("{label}  GlyphCraft cannot read the source: {why}");
            if as_json {
                warn(&line);
                return Ok(());
            }
            out(&line)
        };
        for (path, label) in jobs {
            let opened = glyphcraft_engine::guard::catch_panic(|| glyphcraft_engine::io::open(path, None).map_err(|e| e.to_string()));
            let (font, warnings) = match opened {
                Ok(Ok((f, w))) => (super::with_names(f, settings), w),
                Ok(Err(e)) => {
                    cannot_read(label, &e)?;
                    unreadable.push(label.clone());
                    continue;
                }
                Err(panic) => {
                    cannot_read(label, &format!("internal error: {panic}"))?;
                    unreadable.push(label.clone());
                    continue;
                }
            };
            let new: Vec<SourceReport> = if instances {
                let list: Vec<InstanceJob> = font
                    .instances
                    .iter()
                    .enumerate()
                    .filter(|(_, i)| i.exports && i.kind.as_deref() != Some("variable"))
                    .map(|(index, i)| InstanceJob { index, name: i.name.clone() })
                    .collect();
                if list.is_empty() {
                    skipped.push(label.clone());
                    continue;
                }
                variable::check_instances(path, label, settings, &font.family_name, &list, |i| instance_font(&font, i, path, settings))
            } else {
                if font.masters.len() < 2 {
                    skipped.push(label.clone());
                    continue;
                }
                let setting = compile::var::variable_targets(&font).first().copied().flatten();
                let space = space_of(&font, setting);
                let mut r =
                    variable::check_variable(path, label, settings, space.as_ref().ok(), || variable_font(&font, setting, path, settings, &warnings));
                if let Err(e) = &space {
                    r.notes.push(format!("GlyphCraft's designspace: {e}; the reference's axes and instances are the locations"));
                }
                vec![r]
            };
            if !as_json {
                for r in &new {
                    out(glyphcraft_oracle::render(r).trim_end())?;
                }
            }
            reports.extend(new);
        }
        let summary = glyphcraft_oracle::summarise(&reports);
        let measure = variable::measure(&reports);
        let what = if instances { "instances" } else { "variable fonts" };
        let skip_why = if instances { "without an exported static instance" } else { "with one master" };
        let doc = json!({ "tool": build, "sources": reports, "summary": summary, "measure": measure, "skipped": skipped, "unreadable": unreadable });
        if as_json {
            out(&serde_json::to_string_pretty(&doc).map_err(|e| Failure::Failed(e.to_string()))?)?;
        } else {
            out("")?;
            out(glyphcraft_oracle::render_summary(&summary).trim_end())?;
            out(&variable::render_measure(what, &measure))?;
            out(&format!("{} sources skipped ({skip_why})", skipped.len()))?;
            if !unreadable.is_empty() {
                out(&format!("{} sources could not be read", unreadable.len()))?;
            }
        }
        super::write_report(files, &doc, as_json)?;
        if unreadable.len() == jobs.len() {
            return Err(Failure::Input("no source could be read".into()));
        }
        let failing = measure.different + measure.failed;
        let found = (failing > 0).then(|| format!("{failing} of {} {what} differ or failed", reports.len()));
        // A source that was not compared says more about the run than a difference, as in every batch.
        match (unreadable.len(), found) {
            (0, None) => Ok(()),
            (0, Some(found)) => Err(Failure::Found(found)),
            (n, found) => {
                let also = found.map(|f| format!("; {f}")).unwrap_or_default();
                Err(Failure::Partial(format!("{n} of {} sources could not be read{also}", jobs.len())))
            }
        }
    }
}
