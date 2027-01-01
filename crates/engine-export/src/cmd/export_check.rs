//! What stops an export, found all at once: `file.exportCheck`, and the problems a failing export
//! command lists in its error. Rows: `file.exportCheck`, `glyphName.invalidBlocksExport`,
//! `compatibility.exportBlocked`, `compile.cmapConflict`.
//!
//! The compiler decides whether a font is written. A check only names every problem where the
//! compiler stops at its first: each job goes through the stages that decide the font's shape
//! ([`glyphcraft_compile::plan`]), with its feature code, and writes nothing.
//!
//! A problem is `{kind, message, glyph?, layer?, character?, position?, codepoint?, glyphs?,
//! entry?, line?, column?, axis?, instances?, document?}`; `kind` is `glyphName`, `codepoint`,
//! `incompatible`, `features`, `glyph`, `axis` or `font`.

pub use glyphcraft_engine_base::cmd::export_check::*;

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;

use glyphcraft_compile::automatic::AutomaticCode;
use glyphcraft_compile::{CompileError, Flavour, Options, information};
use glyphcraft_features::EntryDiagnostic;
use glyphcraft_interp::InterpError;
use glyphcraft_model::glyphdata::{GlyphData, validate};
use glyphcraft_model::{Font, Target};
use serde_json::{Value, json};

use super::compile::{self, Container, Dest, FontSource, Job, Report, Request, Sink};
use super::features_check::{CheckContext, compile_entries};
use super::features_compile::Entries;
use super::features_targets::{CheckTarget, check_targets};
use super::*;
use crate::EngineError;
use crate::params::Params;

/// Most jobs of one document a check looks at.
pub(super) const MAX_JOBS: usize = 64;
/// Most jobs of one document looked at to list what else stops an export that failed, which the
/// person waits for.
const MAX_REFUSAL_JOBS: usize = 8;
/// Most fonts whose files the error of a refused export names.
const MAX_PLANNED_FONTS: usize = 1_000;

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        query "file.exportCheck",
        "Check Export",
        [],
        None,
        "{document?: title, path or reference, tab?: \"otf\" (default)|\"variable\", params?: {…}} what would stop an export of the document (default: the active one) or keep one of its fonts from being written, all at once and without writing anything. tab and params name the export: the parameters of file.exportStatic (otf; with strict, its default, an instance that cannot be interpolated is an error, and with strict false it is listed in skipped) or file.exportVariable (variable). Checked: the names of the exported glyphs, code points given to two glyphs, layers that do not match, axes that turn back in a variable font, the feature code of each font (of a variable font as its export compiles it, and at each master), and everything else that decides a font's glyphs and tables; outlines are not prepared. At most 64 fonts are checked; a warning says when there are more. A failing export lists the errors of its first 8 fonts the same way in its message → {tab, document, ok, errors: [{kind: \"glyphName\"|\"codepoint\"|\"incompatible\"|\"features\"|\"glyph\"|\"axis\"|\"font\", message, glyph?, layer?, character?, position? (from 1), codepoint?, glyphs?, entry?: {kind, name, index?}, line?, column?, axis?: tag (axis: it turns back in this variable font), instances?: [name], masters?: [name] (variable: the masters whose feature code meets the error, when not every master), document? and documentId? (of a refused export)}], more?: errors not listed, skipped: [{instance, source, reason, glyphs?: [{glyph, layer?, message}]}], warnings: [text] (also each custom parameter that has no effect in this kind of export or is not supported), rulesLeftOut?: [text] (those of the warnings that say which rules of the feature code are left out because they need glyphs that aren't exported: a line with the count, then a line for each rule), kerningLeftOut?: [text] (the same for the kerning pairs), withoutColor?: [text] (of a color font: which common apps show letters without their color), files: how many font files it would write for the fonts checked (otf), installedElsewhere?: [path] (with testInstall in params: installed fonts of the same family that Test Install did not write and leaves as they are; at most 20)}",
        has_doc,
        export_check
    )]
}

// ── The single checks ───────────────────────────────────────────────────────────────────────────

/// The exported glyphs whose names break the naming rules, with the position of the bad character
/// (`glyphName.invalidBlocksExport`). File › Export refuses such a font; `font.compile` writes a
/// valid name with a warning instead.
pub(super) fn glyph_names(font: &Font, found: &mut Problems) {
    for g in font.glyphs.iter().filter(|g| g.export) {
        if let Err(e) = validate(&g.name, true) {
            let at = e.character.map(|_| e.position.saturating_add(1));
            found.add(
                "glyphName",
                format!("glyph `{}`: illegal glyph name: {e}", g.name),
                None,
                json!({ "glyph": g.name, "character": e.character.map(String::from), "position": at }),
            );
        }
    }
}

/// Whether every exported glyph has a name an export may write.
pub(super) fn glyph_names_ok(font: &Font) -> bool {
    font.glyphs.iter().filter(|g| g.export).all(|g| validate(&g.name, true).is_ok())
}

/// Whether `e` is the compiler refusing the font, so that a check can say what else it would
/// refuse.
fn refuses_the_font(e: &EngineError) -> bool {
    use CompileError as C;
    matches!(
        e,
        EngineError::Compile(
            C::Glyph { .. } | C::DuplicateCodepoint { .. } | C::Features(_) | C::Incompatible(_) | C::Interp(InterpError::Incompatible { .. })
        )
    )
}

// ── Checking an export ──────────────────────────────────────────────────────────────────────────

/// What an export builds from a font.
pub(super) enum Build<'a> {
    Static {
        jobs: &'a [Job],
        req: &'a Request,
    },
    /// The variable fonts of these settings (`None`: the whole designspace), written to `dest`.
    Variable {
        settings: &'a [Option<usize>],
        dest: &'a Dest,
        /// The files each font is written as, where its setting does not say otherwise.
        flavours: &'a [Flavour],
        containers: &'a [Container],
    },
}

/// One font of an export, as its checks read it.
pub(super) struct Subject<'a> {
    /// The open document's id; `None` for a project's font.
    pub id: Option<u64>,
    pub title: &'a str,
    pub path: Option<&'a Path>,
    pub font: &'a Font,
    pub data: Arc<GlyphData>,
    /// The included files changed in the document and not written yet.
    pub include_texts: glyphcraft_fea::IncludeTexts,
    pub build: Build<'a>,
    /// Files may land outside the destination ([`Session::export_outside`]).
    pub outside: bool,
}

/// The warning of a check that looked at `checked` of an export's `all` fonts.
fn not_all_checked(checked: usize, all: usize) -> String {
    format!("only the first {checked} of the export's {all} fonts {were} checked", were = glyphcraft_model::noun(checked, "was", "were"))
}

/// What a check of one font found besides its problems.
#[derive(Default)]
pub(super) struct Checked {
    pub skipped: Vec<Value>,
    pub warnings: Vec<String>,
    /// Which common apps show letters without their color ([`glyphcraft_color::export::ExportPlan::without_color`]).
    pub without_color: BTreeSet<&'static str>,
    /// How many files a static export would write; of a variable export, how many of the fonts
    /// checked are not skipped.
    pub files: usize,
    /// The names of the files of a static export, in lower case.
    pub names: std::collections::HashSet<String>,
    /// The names of the variable fonts, without extension and with their Export Folder.
    pub stems: Vec<(Option<usize>, String)>,
}

impl Subject<'_> {
    /// What the checks of the feature code read besides the font.
    fn check_context(&self) -> CheckContext {
        CheckContext {
            glyph_data: self.data.clone(),
            include_dir: self.path.and_then(super::shared::source_feature_dir),
            include_texts: self.include_texts.clone(),
            // Nothing of an export's checks is kept.
            includes_key: 0,
            automatic: AutomaticCode::default(),
        }
    }

    /// Adds everything that stops this export, of at most `limit` of its jobs.
    pub(super) fn check(&self, found: &mut Problems, limit: usize) -> Result<Checked> {
        glyph_names(self.font, found);
        match &self.build {
            Build::Static { jobs, req } => {
                let mut report = Report::default();
                let sink = Sink::new(&req.dest, false, self.outside)?;
                let all = jobs.len();
                let jobs = jobs.get(..limit).unwrap_or(jobs);
                let source = FontSource { title: self.title, path: self.path, include_texts: &self.include_texts };
                compile::check(self.font, source, &self.data, jobs, req, sink, &mut report, found)?;
                // A font refused for its glyphs never reached its feature code.
                if !found.is_empty() && !found.has("features") {
                    let font = crate::export_steps::linked(self.font, self.path, &self.data, &mut report.warnings)?;
                    self.feature_code(&font, found);
                }
                // Each job reports what preparing the font reports.
                let mut seen = BTreeSet::new();
                report.warnings.retain(|w| seen.insert(w.clone()));
                if jobs.len() < all {
                    report.warnings.push(not_all_checked(jobs.len(), all));
                }
                let without_color = jobs.iter().filter_map(|job| glyphcraft_color::export::plan(self.font, &job.target).without_color()).collect();
                Ok(Checked {
                    skipped: report.skipped,
                    warnings: report.warnings,
                    without_color,
                    files: report.planned,
                    names: report.names,
                    ..Checked::default()
                })
            }
            Build::Variable { settings, dest, .. } => {
                let mut warnings = Vec::new();
                let (mut skipped, mut files, mut stems) = (Vec::new(), 0usize, Vec::new());
                let mut named = std::collections::HashSet::new();
                let mut folds = crate::astray::Folds::default();
                let sink = Sink::new(dest, false, self.outside)?;
                let font = crate::export_steps::linked(self.font, self.path, &self.data, &mut warnings)?;
                let own = glyphcraft_compile::var::with_subspace_settings(&font)?;
                let font = own.as_ref().unwrap_or(&font);
                let options = Options {
                    glyph_data: glyphcraft_compile::DataRef(Some(self.data.clone())),
                    ..compile::source_options(self.path, &self.include_texts)
                };
                for &setting in settings.iter().take(limit) {
                    crate::work::check()?;
                    let label = setting.and_then(|i| font.instances.get(i)).map(|i| i.name.as_str());
                    // Names that cannot be made are the compile's to report.
                    let stem = glyphcraft_compile::var::names::variable_names(font, setting).map(|n| n.file_stem).unwrap_or_default();
                    let folder = match compile::variable_folder(font, setting, dest, &sink, std::iter::once(format!("{stem}.ttf"))) {
                        Ok(folder) => folder,
                        Err(reason) => {
                            skipped.push(compile::skip_variable(label.unwrap_or("default"), &reason));
                            continue;
                        }
                    };
                    stems.push((setting, folder.map_or_else(|| stem.clone(), |folder| crate::export_steps::in_folder(&folder, &stem))));
                    files = files.saturating_add(1);
                    warnings.extend(compile::same_file_name(&mut named, format!("{stem}.ttf")));
                    match glyphcraft_compile::var::incompatible_glyphs(font, setting) {
                        Ok(list) => list.iter().for_each(|(glyph, mismatches)| {
                            let left_out = font.glyph(glyph).is_some_and(|g| !g.export);
                            let user = glyphcraft_compile::left_out::built_from(font, glyph).filter(|_| left_out);
                            incompatible(found, label, glyph, mismatches, user);
                        }),
                        Err(e) => found.add("font", e.to_string(), label, Value::Null),
                    }
                    // Any other error is said above.
                    if let Err(e @ CompileError::TooManyGlyphs(_)) = glyphcraft_compile::var::fits_in_one_file(font, setting) {
                        found.add("font", e.to_string(), label, Value::Null);
                    }
                    // Where no designspace can be built, that is said above.
                    for fault in glyphcraft_compile::var::turned_axes(font, setting).unwrap_or_default() {
                        let tag = font.axes.get(fault.axis).map(|axis| axis.tag.as_str());
                        found.add("axis", fault.message, label, json!({ "axis": tag }));
                    }
                    add_shared(found, label, &glyphcraft_compile::var::shared_codes(font, setting, &Options::default()).unwrap_or_default());
                    folds.add_variable(font, setting);
                    // Nor where the code does not compile.
                    if let Ok(Some(warning)) = glyphcraft_compile::var::rules_left_out(font, setting, &options)
                        && !warnings.contains(&warning)
                    {
                        warnings.push(warning);
                    }
                }
                folds.before(&mut warnings);
                self.variable_feature_code(font, found)?;
                if limit < settings.len() {
                    warnings.push(not_all_checked(limit, settings.len()));
                }
                // A variable font has no SVG table: the color plan at the default master, without it.
                let plan = font.default_master().map(|m| glyphcraft_color::export::plan(font, &Target::Master(m.id.clone())));
                let plan = plan.map(|plan| glyphcraft_color::export::ExportPlan { svg: None, sbix: None, cbdt: None, ..plan });
                let without_color = plan.ok().and_then(|plan| plan.without_color()).into_iter().collect();
                Ok(Checked { skipped, warnings, without_color, files, stems, ..Checked::default() })
            }
        }
    }

    /// The files the export would write, each font as `{instance, source, files: [{name, container}], document,
    /// documentId?, destination?}`: of the first `limit` fonts whose names can be made.
    fn planned(&self, limit: usize) -> Vec<Value> {
        let entry = |label: &str, source: &str, dest: &Dest, files: Vec<Value>| {
            let mut out = json!({ "instance": label, "source": source, "files": files, "document": self.title });
            if let Some(out) = out.as_object_mut() {
                if let Some(id) = self.id {
                    out.insert("documentId".into(), json!(id));
                }
                match dest {
                    Dest::Memory => {}
                    Dest::Folder(folder) => {
                        out.insert("destination".into(), json!(compile::absolute(folder).to_string_lossy()));
                    }
                    Dest::File(file) => {
                        out.insert("path".into(), json!(compile::absolute(file).to_string_lossy()));
                    }
                }
            }
            out
        };
        match &self.build {
            Build::Static { jobs, req } => jobs
                .iter()
                .take(limit)
                .filter_map(|job| Some(entry(&job.label, job.source, &req.dest, compile::unbuilt_files(self.font, job, req, self.title)?)))
                .collect(),
            Build::Variable { settings, dest, flavours, containers } => {
                // The settings are those of this font. Where it cannot be made, the error of the export says so.
                let own = glyphcraft_compile::var::with_subspace_settings(self.font).ok().flatten();
                let font = own.as_ref().unwrap_or(self.font);
                let named = |setting: Option<usize>| {
                    let label = setting.and_then(|i| font.instances.get(i)).map_or("default", |i| i.name.as_str());
                    let stem = glyphcraft_compile::var::names::variable_names(font, setting).ok()?.file_stem;
                    let folder = crate::export_steps::setting_folder(font, setting).ok()?.filter(|_| !matches!(dest, Dest::File(_)));
                    let containers = crate::export_steps::setting_containers(font, setting, containers, &mut Vec::new());
                    let mut files = Vec::with_capacity(flavours.len().saturating_mul(containers.len()));
                    for &flavour in *flavours {
                        for container in &containers {
                            let mut name = format!("{stem}.{}", container.extension(flavour));
                            if flavours.len() > 1 {
                                name = format!("{}/{name}", Container::Plain.extension(flavour));
                            }
                            if let Some(folder) = &folder {
                                name = crate::export_steps::in_folder(folder, &name);
                            }
                            files.push(json!({ "name": name, "container": container.name() }));
                        }
                    }
                    Some(entry(label, "variable", dest, files))
                };
                settings.iter().take(limit).filter_map(|&setting| named(setting)).collect()
            }
        }
    }

    /// The feature code of `font`, the subject's with its linked sources, as Font Info compiles it,
    /// for the first master. What the code cannot be compiled for (a value missing in the master)
    /// is the export's to report.
    fn feature_code(&self, font: &Font, found: &mut Problems) {
        let Ok(master) = font.default_master() else { return };
        let raw = json!({});
        let Ok(p) = Params::new("file.exportCheck", &raw) else { return };
        let Ok(values) = glyphcraft_compile::token_values(font, &self.data, &master.id) else { return };
        let cx = self.check_context();
        let entries = Entries::exported(font, &Target::Master(master.id.clone()), &self.data, &cx.automatic);
        if let Ok(list) = compile_entries(font, &entries, &master.id, &cx, &values, &p) {
            features(found, font, None, &list);
        }
    }
}

impl Subject<'_> {
    /// The feature code of `font` as the variable export compiles it (variable syntax lowered for
    /// the variable font, number tokens of metric statements resolved at every master), checked
    /// with each master's own code as well: an error the variable compile meets names the masters
    /// whose code meets it, unless that is every master. Errors only a master's own code meets
    /// (variable syntax a static font cannot hold) are not the variable export's and are left
    /// out. A font without a usable designspace is reported by the compatibility check instead.
    fn variable_feature_code(&self, font: &Font, found: &mut Problems) -> Result<()> {
        if glyphcraft_compile::var::feature_layout(font).is_err() {
            return Ok(());
        }
        let cx = self.check_context();
        let mut targets = vec![CheckTarget::Variable];
        targets.extend(font.masters.iter().map(|m| CheckTarget::Master(m.id.clone())));
        let check = check_targets(font, &font.features, &cx, targets)?;
        let masters: Vec<&str> = check
            .targets
            .iter()
            .filter_map(|(t, _)| match t {
                CheckTarget::Master(id) => Some(font.masters.iter().find(|m| m.id == *id).map_or(id.as_str(), |m| m.name.as_str())),
                _ => None,
            })
            .collect();
        let place = |d: &EntryDiagnostic| d.place.as_ref().map(|p| (p.entry, p.range.start));
        let mut unknown: BTreeSet<&str> = BTreeSet::new();
        for d in check.found.iter().filter(|d| d.targets.first() == Some(&0)) {
            // A name no glyph has is one error, however often the code uses it.
            if d.found.diagnostic.glyph.as_deref().is_some_and(|name| !unknown.insert(name)) {
                continue;
            }
            // A token read at every master names in its message the first one it fails at; the
            // masters' own code gives the message without the name.
            let message = d.found.message();
            let named = masters.iter().position(|m| message.contains(&at_master(m)));
            let own = named.and_then(|i| masters.get(i)).map(|m| message.replacen(&at_master(m), "", 1));
            let same = own.and_then(|own| check.found.iter().find(|e| e.found.message() == own && place(&e.found) == place(&d.found)));
            let met = |i: &usize| {
                let target = i.saturating_add(1);
                named == Some(*i) || d.targets.contains(&target) || same.is_some_and(|e| e.targets.contains(&target))
            };
            let hit: Vec<&str> = (0..masters.len()).filter(met).filter_map(|i| masters.get(i).copied()).collect();
            let named = if hit.len() < masters.len() { hit } else { Vec::new() };
            features_at(found, font, None, std::slice::from_ref(&d.found), &named);
        }
        Ok(())
    }
}

/// How the message about a token of variable feature code names the master it fails at.
fn at_master(name: &str) -> String {
    format!("in master `{name}`: ")
}

/// Document `doc` as an export of `build` reads it.
pub(super) fn subject<'a>(s: &Session, doc: &'a crate::DocState, build: Build<'a>) -> Result<Subject<'a>> {
    Ok(Subject {
        id: Some(doc.id),
        title: &doc.title,
        path: doc.path.as_deref(),
        font: &doc.font,
        data: s.glyph_data_of(doc)?,
        include_texts: doc.changed_includes().clone(),
        build,
        outside: s.export_outside(),
    })
}

/// Refuses an export before it builds when a font has a glyph name no export may write, listing
/// everything else that would stop it.
pub(super) fn refuse_names(subjects: &[Subject<'_>]) -> Result<()> {
    if subjects.iter().all(|s| glyph_names_ok(s.font)) { Ok(()) } else { Err(refusal(subjects, None)) }
}

/// The error of an export of `subjects` stopped by `cause` (by its glyph names when there is
/// none), listing everything that stops it. An error that is not about the font is returned as it
/// came.
pub(super) fn refusal(subjects: &[Subject<'_>], cause: Option<EngineError>) -> EngineError {
    let cause = match cause {
        Some(e) if !refuses_the_font(&e) => return e,
        cause => cause,
    };
    let mut found = Problems::default();
    for subject in subjects {
        match subject.check(&mut found, MAX_REFUSAL_JOBS) {
            Ok(_) => {}
            Err(EngineError::Cancelled) => return EngineError::Cancelled,
            Err(e) => found.add("font", e.to_string(), None, Value::Null),
        }
        found.in_document(subject.title, subject.id);
    }
    if let Some((e, subject)) = cause.as_ref().zip(subjects.first()) {
        let listed = match e {
            EngineError::Compile(CompileError::Features(_)) => found.has("features"),
            EngineError::Compile(CompileError::Incompatible(_) | CompileError::Interp(InterpError::Incompatible { .. })) => found.has("incompatible"),
            EngineError::Compile(CompileError::DuplicateCodepoint { .. }) => found.has("codepoint"),
            e => found.list.iter().any(|p| p.get("message").and_then(Value::as_str) == Some(e.to_string().as_str())),
        };
        // The check stops before the stages that draw and write, where the build may have stopped.
        match subjects.len() {
            _ if listed => {}
            1 => add_error(&mut found, subject.font, None, e),
            _ => found.add("font", e.to_string(), None, Value::Null),
        }
    }
    let message = match cause {
        // The listed one names the feature and the line.
        Some(EngineError::Compile(CompileError::Features(_))) if !found.list.is_empty() => found.message(),
        Some(e) if found.list.len() <= 1 => e.to_string(),
        _ => found.message(),
    };
    with_planned(EngineError::Problems { message, data: Box::new(Value::Object(found.json())) }, subjects)
}

/// `e` with the files the export of `subjects` would have written as `planned` in its data.
fn with_planned(mut e: EngineError, subjects: &[Subject<'_>]) -> EngineError {
    if let EngineError::Problems { data, .. } = &mut e
        && let Some(data) = data.as_object_mut()
    {
        let mut planned = Vec::new();
        for subject in subjects {
            planned.extend(subject.planned(MAX_PLANNED_FONTS.saturating_sub(planned.len())));
        }
        data.insert("planned".into(), json!(planned));
    }
    e
}

/// The error of an export of `subjects` that wrote nothing. Where a code point on two glyphs kept fonts from being made, it
/// lists everything that stops the export, as [`refusal`] does; else why each font was skipped.
pub(super) fn nothing_written(subjects: &[Subject<'_>], skipped: &[Value]) -> EngineError {
    if !skipped.iter().any(compile::shares_a_code) {
        return with_planned(nothing_built(skipped), subjects);
    }
    match refusal(subjects, None) {
        // The check looks at the first fonts only.
        EngineError::Problems { message, .. } if message.is_empty() => with_planned(nothing_built(skipped), subjects),
        e => e,
    }
}

// ── file.exportCheck ────────────────────────────────────────────────────────────────────────────

/// The warnings for custom parameters without effect in the first [`MAX_JOBS`] of `builds`
/// (`font.customParameters.effective`).
pub(super) fn idle_parameters(doc: &crate::DocState, data: &GlyphData, builds: impl Iterator<Item = information::Build>) -> Result<Vec<String>> {
    let builds: Vec<information::Build> = builds.take(MAX_JOBS).collect();
    // The check itself has reported what the linked files say.
    let font = crate::export_steps::linked(&doc.font, doc.path.as_deref(), data, &mut Vec::new())?;
    super::custom_params_effective::warnings(&font, &builds)
}

fn export_check(s: &mut Session, v: &Value) -> Result<Value> {
    let s: &Session = s;
    let p = Params::new("file.exportCheck", v)?;
    let doc = super::shared::named_or_active(s, &p, "document")?;
    let given = match p.get("params") {
        None | Some(Value::Null) => json!({}),
        Some(Value::Object(m)) => Value::Object(m.clone()),
        Some(_) => return Err(p.bad("`params` must be a JSON object")),
    };
    let tab = p.opt_str("tab")?.unwrap_or("otf");
    let mut found = Problems::default();
    let checked = match tab {
        "otf" => {
            let p = Params::new("file.exportStatic", &given)?;
            let chosen = super::compile_export::subset(&p, &doc.font)?;
            let font = chosen.as_ref().unwrap_or(&doc.font);
            let plan = super::compile_export::static_plan(s, &p, font)?;
            let mut checked = Subject { font, ..subject(s, doc, Build::Static { jobs: &plan.jobs, req: &plan.req })? }.check(&mut found, MAX_JOBS)?;
            // The instances the export leaves out before it builds.
            checked.skipped.splice(0..0, plan.skipped);
            checked.warnings.extend(idle_parameters(doc, &*s.glyph_data()?, plan.jobs.iter().map(|j| information::Build::Static(j.target.clone())))?);
            checked
        }
        "variable" => {
            let p = Params::new("file.exportVariable", &given)?;
            let chosen = super::compile_export::subset(&p, &doc.font)?;
            let font = chosen.as_ref().unwrap_or(&doc.font);
            let settings = compile::picked_settings(&p, font)?;
            let dest = Dest::read(&p)?;
            let mut checked = Subject {
                font,
                ..subject(
                    s,
                    doc,
                    Build::Variable { settings: &settings, dest: &dest, flavours: &[Flavour::TrueType], containers: &[Container::Plain] },
                )?
            }
            .check(&mut found, MAX_JOBS)?;
            checked.warnings.extend(idle_parameters(doc, &*s.glyph_data()?, settings.iter().map(|i| information::Build::Variable(*i)))?);
            checked
        }
        other => return Err(p.bad(format!("`tab` is \"otf\" or \"variable\", got \"{other}\""))),
    };
    let mut out = found.json();
    out.insert("tab".into(), json!(tab));
    out.insert("document".into(), json!(doc.title));
    out.insert("ok".into(), json!(found.is_empty() && checked.files > 0));
    out.insert("skipped".into(), json!(checked.skipped));
    out.insert("warnings".into(), json!(checked.warnings));
    let rules: Vec<&String> = checked.warnings.iter().filter(|w| glyphcraft_compile::layout::tells_rules_left_out(w)).collect();
    if !rules.is_empty() {
        out.insert("rulesLeftOut".into(), json!(rules));
    }
    let pairs: Vec<&String> = checked.warnings.iter().filter(|w| glyphcraft_compile::lost_kerning::tells_pairs_left_out(w)).collect();
    if !pairs.is_empty() {
        out.insert("kerningLeftOut".into(), json!(pairs));
    }
    if tab == "otf" {
        out.insert("files".into(), json!(checked.files));
    }
    if !checked.without_color.is_empty() {
        out.insert("withoutColor".into(), json!(checked.without_color));
    }
    let p = Params::new("file.exportCheck", &given)?;
    if p.bool_or("testInstall", false)?
        && let Some(found) = installed_elsewhere(s, &p, doc)?
    {
        out.insert("installedElsewhere".into(), json!(found));
    }
    Ok(Value::Object(out))
}

/// The installed fonts of the document's families that Test Install did not write; `None` where it has no folder to install into.
pub(super) fn installed_elsewhere(s: &Session, p: &Params, doc: &crate::DocState) -> Result<Option<Vec<String>>> {
    use super::installed_elsewhere::{find, folded};
    let Ok(user) = super::test_install::folder(s, p) else { return Ok(None) };
    let own = doc.font.instances.iter().map(|i| glyphcraft_fontinfo::warnings::family_of(&doc.font, i));
    let families = own.chain([doc.font.family_name.as_str()]).map(folded).filter(|name| !name.is_empty()).collect();
    Ok(Some(find(s, user, &families)?.iter().map(|path| path.to_string_lossy().into_owned()).collect()))
}
