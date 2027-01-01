//! The audit commands (M3.17): run the outline checks of `glyphcraft-audit` on the open document,
//! list and describe them, return the last run's results, and fix what they report
//! (`docs/spec/21-qa.md` §§ 3–5).
//!
//! A run examines every layer of the selected glyphs except backup layers and returns the result
//! document of § 4. The last run of each document is kept for `audit.results` and for
//! `audit.fix {results}`; a glyph edited since then makes its results `stale`.
//!
//! `audit.fix` works in the stages of `docs/spec/21-qa.md` § 5 "Fix calls". First the Font Info
//! fixes, each run once through its command (`audit_fix_info`), for findings of any scope. Then
//! each layer: every fix with the engine command its check names, in the order of
//! `audit.outlineFixOrder`, re-checking the layer (or glyph) before every step so each command
//! gets the current addresses. Findings of compiled instances are fixed on the master layers of
//! their source glyph, from the selection's findings; the calls of the steps M3 did not have are
//! built in `audit_fix_glyph`. The unfixed layer is first copied to a backup layer of its master
//! (decision D12), and the whole call is one undo step.

pub mod cache;
pub mod checks_run;
pub mod file_runs;
pub mod font_steps;
pub mod gathered;
pub mod guard;
pub mod ink;
#[path = "audit_listing.rs"]
pub mod listing;
#[path = "audit_queries.rs"]
pub mod queries;
pub mod staged;

pub use glyphcraft_engine_base::cmd::audit::*;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_audit::profile::{self as prof, DocumentSettings};
use glyphcraft_audit::{self as audit, AuditContext, CHECKS, CheckScope, CheckSpec, Config, CurveType, Finding, FixSpec, Profile, Severity};
use glyphcraft_geom::curve_faults::MAX_STRAIGHTEN;
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Font, Glyph, Layer, Path, Shape};
use serde_json::{Map, Value, json};

use self::checks_run::{ChecksRun, Found, Listed};
use self::gathered::Raw;
use self::guard::{Faults, Guard, Harm, Raised, Seen};
use super::audit_config_file;
use super::audit_services::EngineServices;
use super::common::components_by_lock;
use super::glyph_selector::{Rules, names_in, unknown_warnings};
use super::*;
use crate::file_access::PerReader;
use crate::params::Params;
use crate::{DocState, EngineError, work};

const SCHEMA: &str = "glyphcraft.audit/1";
/// Most entries in a `checks`, `exclude`, `groups` or `scope` list.
const MAX_PATTERNS: usize = 1024;
/// Longest check id or pattern, in bytes.
const MAX_PATTERN_LEN: usize = 256;
/// Most ids in a `masters` or `layers` list.
const MAX_IDS: usize = 1024;
/// Most result ids one `audit.fix` call takes.
const MAX_RESULT_IDS: usize = 100_000;
/// Most thresholds one `config` object may set.
const MAX_CONFIG_ENTRIES: usize = 1024;
/// Largest `maxResults`.
const MAX_MAX_RESULTS: i64 = 1_000_000;
/// Most results one document lists; the rest are counted in `summary.truncated`.
const MAX_REPORTED: usize = 100_000;
const GROUPS: [&str; 18] = [
    "outlines",
    "components",
    "anchors",
    "glyphset",
    "metrics",
    "names",
    "tables",
    "layout",
    "variations",
    "hinting",
    "kerning",
    "family",
    "files",
    "sources",
    "color",
    "vendor",
    "cid",
    crate::extensions::MODULE_CHECK_GROUP,
];
const SCOPES: [&str; 3] = ["source", "binary", "family"];
/// `audit.outlineFixOrder`, the layer steps `audit.fix` builds calls for, in the order of § 5
/// "Fix calls" (steps 7 to 33): emptied glyphs and component repairs first, then direction, since
/// what a union keeps depends on it, then the outline clean-up, overlap removal, clean-up and
/// direction again for what those left, then extremes, curve type, node types and handles, metric lines, start points, compatibility and
/// rounding, and last anchors and widths.
const FIX_ORDER: [&str; 30] = [
    "clearGlyph",
    "flattenComponents",
    "removeDuplicateComponents",
    "decomposeComponents",
    "realignComponents",
    "correctPathDirection",
    "closePaths",
    "removeDuplicateContours",
    "eraseOpenCorners",
    "tidyPaths",
    "removeOverlap",
    "deleteTinyContours",
    "tidyPaths",
    "correctPathDirection",
    "addExtremes",
    "addInflections",
    "convertCurveType",
    "setSmooth",
    "alignHandles",
    "harmonize",
    "snapHandles",
    "snapToMetric",
    "setStartPoint",
    MATCH,
    "fixCompatibility",
    "roundCoordinates",
    "removeDuplicateAnchors",
    "addAnchors",
    "updateMetrics",
    "zeroMarkWidths",
];
/// The layer steps that change no outline of their own, or only its order (§ 5 "Fix calls" steps 7 to 11, `matchMasters`
/// and 30 to 33): `safeOnly` does not skip them on a layer with components.
const NOT_OUTLINE_STEPS: [&str; 10] = [
    "clearGlyph",
    "flattenComponents",
    "removeDuplicateComponents",
    "decomposeComponents",
    "realignComponents",
    MATCH,
    "removeDuplicateAnchors",
    "addAnchors",
    "updateMetrics",
    "zeroMarkWidths",
];
/// The layer steps whose commands go by the font's alignment setting: alignment itself, and the metrics keys, which do
/// not set the metrics of an aligned composite. Neither moves a component the step does not name.
const READS_ALIGNMENT: [&str; 2] = ["realignComponents", "updateMetrics"];
/// The step that puts the shapes and first nodes of a glyph's layers in one order.
const MATCH: &str = "matchMasters";
/// Why a layer's outline steps are left out under `safeOnly`.
const HAS_COMPONENTS: &str = "the layer has components: its outline fixes need safeOnly: false";
/// Most levels of nested components `audit.fix` decomposes before it unites a composite.
const MAX_DECOMPOSE_LEVELS: usize = 32;
/// Why a fix with no call `audit.fix` can make is left out.
const NO_FIX_CALL: &str = "audit.fix cannot carry this fix out yet";
/// The fix `audit.fix` makes on the files of a family together.
const SYNC_FAMILY_VALUES: &str = "syncFamilyValues";
const NO_FILE_FIX_CALL: &str = "audit.fix cannot carry this fix out on a compiled font: fix the source and export again";
/// Added to the largest deviation the almost-straight check reported, so the reported curves fall
/// strictly inside Tidy up Paths' `straighten` limit.
const STRAIGHTEN_MARGIN: f64 = 1e-6;
const FIX_LABEL: &str = "Fix Audit Results";
const NO_RUN: &str = "no audit has run on this document since it was opened: run audit.run first";

/// The audit area's state on a document: the last run, which `audit.results` and `audit.fix`
/// read, and a run of `audit.start` not yet finished or cancelled. Both are document
/// extensions ([`crate::slots`]), so a failing command puts them back with the document.
pub trait DocAuditExt {
    fn audit_run(&self) -> Option<&KeptRun>;
    fn keep_audit_run(&mut self, run: KeptRun);
    /// Drops the last run; whether there was one.
    fn clear_audit_run(&mut self) -> bool;
    fn audit_staged(&self) -> Option<Arc<std::sync::Mutex<staged::Staged>>>;
    fn set_audit_staged(&mut self, staged: staged::Staged);
    fn clear_audit_staged(&mut self);
}

/// The last run of a document, for each reader: a run compiles the feature code with the files it includes, and its results
/// tell what stands in them.
type KeptRuns = PerReader<Arc<KeptRun>>;
/// The run in progress on a document, for each reader.
type StagedRuns = PerReader<Arc<std::sync::Mutex<staged::Staged>>>;

impl DocAuditExt for DocState {
    fn audit_run(&self) -> Option<&KeptRun> {
        self.ext::<KeptRuns>()?.get().map(Arc::as_ref)
    }

    fn keep_audit_run(&mut self, run: KeptRun) {
        let mut runs = self.ext::<KeptRuns>().cloned().unwrap_or_default();
        runs.put(Arc::new(run));
        self.set_ext(runs);
    }

    fn clear_audit_run(&mut self) -> bool {
        let Some(mut runs) = self.ext::<KeptRuns>().filter(|runs| runs.get().is_some()).cloned() else { return false };
        runs.forget();
        self.set_ext(runs);
        true
    }

    fn audit_staged(&self) -> Option<Arc<std::sync::Mutex<staged::Staged>>> {
        self.ext::<StagedRuns>()?.get().cloned()
    }

    fn set_audit_staged(&mut self, staged: staged::Staged) {
        let mut runs = self.ext::<StagedRuns>().cloned().unwrap_or_default();
        runs.put(Arc::new(std::sync::Mutex::new(staged)));
        self.set_ext(runs);
    }

    fn clear_audit_staged(&mut self) {
        if let Some(mut runs) = self.ext::<StagedRuns>().cloned() {
            runs.forget();
            self.set_ext(runs);
        }
    }
}

pub fn specs() -> Vec<CommandSpec> {
    let mut v = run_specs();
    v.extend(staged::specs());
    v.extend(queries::specs());
    v.extend(listing::specs());
    v
}

fn run_specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "audit.run",
            "Run Audit",
            [],
            None,
            "{target?: \"document\" | path | [paths] (default the open document; several files or a folder of compiled fonts are also one family), profile?: id (default the document's default profile, else the application's, else universal), checks?: [id | prefix*], exclude?: [id | prefix*], groups?: [group], scope?: [\"source\" | \"binary\" | \"family\"], glyphs?: [names, indexes, first-last ranges, /CID] (entries that match nothing are warned about), glyphFile?: path (the same entries in a file), configFile?: path (a configuration file of the reference checker, TOML or YAML: explicit_checks and exclude_checks, used when the call gives no checks or exclude; overrides of severities; thresholds in tables named by check id; shaping.test_directory; skip_network; other keys are warned about), masters?: [ids] (only layers and results of those masters), layers?: [ids], minSeverity?: \"info\" | \"warn\" | \"fail\", config?: {checkId: {threshold: number}}, values?: {name: value} (project values for this run, over the source's own: vendorId, defaultUrl…), maxResults?: count = 100, includePassed?: bool = false, includeIgnored?: bool = false, network?: bool = false, all?: bool = false} runs the checks of every scope and changes nothing: layer checks on every layer of the selected glyphs except backup layers (or the layers in `layers`), glyph and source checks on the source, binary checks on each compiled font (a source's exporting instances and variable font are compiled in memory as TrueType, and the static instances also as CFF when a selected check needs CFF outlines; their results name the source field behind a compiled value), family checks on two or more fonts. Turned-on check modules (none in safe mode) run next to the built-in checks of their scope (layers, the source, each compiled font, or the family), under any profile that has checks of that scope unless the profile excludes them; a profile's checks, exclude and overrides may name them. Their results have the check id check.plugin.<module>.<name>, group plugin and no fix, and a module that fails is listed once in checks with status error and a message. On a compiled font the outline checks read the decoded file and checks that need source data are skipped. A check whose preconditions do not hold, or that had nothing to read, is skipped with the reason. A reference checker id, current or old, stands for the checks that carry out what it checks, and like there a part of one selects every id that holds it. A pattern that matches no check is an error. A capped check with more than maxResults results in one font, those minSeverity, masters and the ignore list leave, gives one info result with the count instead, whatever minSeverity is. Results on the source's ignore list are counted in summary.ignored and listed only with includeIgnored. A run on the open document is kept for audit.results and audit.fix, and the last run on one path (of the eight last audited) for audit.results with that target; the next run on the open document reuses the layer-check results of each glyph that has not changed since, when the glyphs its components reach, the rest of the font, the layer checks and their settings have not changed either (all: true examines every glyph again). A result's fix gives the audit.fix call that carries it out: {results: [id]} on the open document, {target, profile, checks, glyphs, layers} on a source file, {target, profile, checks} on one compiled font file or, for a result about several of them, on all the compiled files of the run. Every run has a new runId, which audit.results, audit.fix and audit.export take to make sure the kept run is still that one → {schema, tool, runId, target: {kind, path, fonts: [{id, name, path, instance, format}]}, document?: {title, revision}, profile, config, summary: {fail, warn, info, passed, skipped, ignored, errors, truncated}, checks: [{id, status, results, reason?, notApplicable?, message?}] (notApplicable: a skipped check that has nothing to look at in this font), results: [{id, check, code, severity, message, location: {font, glyph, master, layer, shapes?, points?, segments?, point?, bounds?, table?, field?, sourceField?, instance?, fonts?, masters?}, data, fix: {available, id?, safe?, description?, command?, params?, via?}, ignored, ignoredReason?, ignoredDate?, stale}], warnings?: [text]}",
            always,
            run
        )
        .files(const { &[FileParam::read("target").keywords(&["document"]), FileParam::read("glyphFile"), FileParam::read("configFile")] }),
        cmd!(
            query "audit.list",
            "List Checks",
            [],
            None,
            "{profile?: id, groups?: [group], scope?: [\"source\" | \"binary\" | \"family\"], fixable?: bool} the registered checks, in registry order → {checks: [{id, label, group, severity, scope, profile, fixable, fix?, fixAvailable, description}]}",
            always,
            list
        ),
        cmd!(
            query "audit.describe",
            "Describe Check",
            [],
            None,
            "{check: id} everything known about one check → {id, label, description, group, family, severity, scope, profile, profiles: [ids], thresholds: [{name, default, min, max, doc}], codes: [message code], fix: {id, command, via (the command audit.fix runs, null when it cannot), fileCommand (the same for a compiled font file), params (for audit.fix; add target for a file), available, safe, description} | null, moreFixes: [{id, command, available, safe, description}] (the fixes offered after the first; audit.fix fixes picks one on a compiled font), preconditions: [text], capped}",
            always,
            describe
        ),
        cmd!(
            query "audit.results",
            "Get Audit Results",
            [],
            None,
            "{checks?: [id | prefix*], exclude?: [id | prefix*], glyphs?: [names], minSeverity?: \"info\" | \"warn\" | \"fail\", fixable?: bool, includeIgnored?: bool, runId?: id (refused unless the kept run is that one), target?: \"document\" (default) | path} the result document of the last audit.run on the target, with its runId, without running anything, narrowed to the matching results. On the open document, a result whose glyph changed since the run has `stale: true`, and the ignore list applies as it is now, also to checks and to summary.passed; on a path (a source, a compiled font or a folder of them), every result is stale once the files changed on disk, and the ignore list is the one the run read. An error when no run of the target is kept (none since the document was opened, or the path is not one of the eight last audited) → the result document of audit.run, with summary.stale",
            always,
            results
        )
        .files(const { &[FileParam::read("target").keywords(&["document"])] }),
        cmd!(
            "audit.fix",
            "Fix Problems",
            [],
            None,
            "{results?: [result id] (from the last audit.run; not with the other filters), runId?: id (refused unless that run is still kept for the target), profile?, checks?: [id | prefix*], exclude?, groups?, glyphs?: [names], masters?: [ids], layers?: [ids], minSeverity?, config?, configFile?: path (as for audit.run), safeOnly?: bool = true, fixes?: [fix id] (compiled font files, refused on the open document: a result takes the first of its fixes, its first fix or its alternatives, that the list names, and results with none of them are skipped; default: each result's first fix), dryRun?: bool = false, keepOriginal?: \"backupLayer\" | \"none\" = \"backupLayer\", maxResults?: count = 100, target?: \"document\" | path, output?: path, outputDir?: path, inPlace?: bool, noClobber?: bool} repairs what the selected results report. On a source file (target a path to one) it opens the source, makes the fixes of the open document on it and writes the result to output (default FONT.fixed.EXT; a format by its extension) or over the input with inPlace, each file atomically; when no fix changed it, a named output or outputDir still gets a copy and otherwise nothing is written; and a designspace, whose copy would name the same UFOs, takes inPlace or an output in another format → {output, applied, backups, skipped, raised, planned? (dryRun), losses?: what the output's format leaves out, remaining: the result document of the same checks on the output}. On a compiled font file (target a path) it runs the checks on the file and then, on a copy, the table repairs in this order, each call reading the previous one's output: tables.delete, tables.regenerateKern, tables.recompileCff, tables.recompileLayout, tables.rebuildCmap, tables.cleanNameRecords, tables.cleanInstances, tables.dropAxis (one call per axis), variations.buildHvar, outlines.removeOverlaps (the reported glyphs) and tables.recalculate (the reported table fields); the copy replaces output (default FONT.fixed.EXT, or the input with inPlace) only when every call succeeded, and fixes that edit a source are skipped; with no call to make, only a named output or outputDir is written, as an unchanged copy → {output, applied: [{fix, command, params, checks, result}], skipped, planned? (dryRun), remaining: the result document of the same checks on the output}. On the files of a family (target a list of paths; outputDir or inPlace, not output) each file gets its own table repairs, and syncFamilyValues gives the fonts a result compares the widest vertical metrics and the compared font's underline values through tables.recalculate values; every output replaces its file only when every call on every file succeeded; with outputDir a file with nothing to fix is copied there → {outputs, applied, skipped, planned?, remaining}. On the open document: First each selected Font Info fix runs once, whatever the scope of its findings: font.info.syncVerticalMetrics, font.info.syncVersion, font.instance.syncStyleLinking, font.info.syncFamilyValues, font.info.sortZones, font.info.clearGeneratedFields, font.info.cleanNames and font.instance.cleanUp, in that order (with filters, their checks run on the source and its compiled instances). Then each selected layer (a result of a compiled instance on every master layer of its source glyph), by running edit.delete (empty glyphs), component.flatten, edit.delete (repeated components), component.decompose, component.enableAutomaticAlignment, path.reverseContours (paths that run the wrong way), path.closeOpenPaths, edit.delete (duplicate contours), path.eraseOpenCorners, path.tidyUpPaths, path.removeOverlap, edit.delete (tiny contours), path.reverseContours again, path.addExtremes, path.addInflections, path.convertToCubic or path.convertToQuadratic, path.toggleNodeType, selection.setPosition (kinked smooth nodes), path.harmonizeNodes, selection.setPosition (almost orthogonal handles), selection.move (points near a metric line), path.makeNodeFirst (start points), glyph.matchMasters (shapes and first nodes in another order from master to master, on all layers of the glyph that interpolate, also those the results do not name), glyph.setShapeOrder, path.reverseContours and path.makeNodeFirst (an order or a start that fits better between masters), path.roundCoordinates, anchor.remove and anchor.add (repeated anchor names), glyph.setAnchors, spacing.setWidth and glyph.updateMetrics (widths from keys or the compared glyph) and spacing.setWidth (mark widths), in that order, on what the checks report then. The unfixed layer is first copied to a backup layer of its master unless keepOriginal is \"none\". All of it is one undo step. safeOnly skips fixes that change the design and the outline fixes of layers with components; with safeOnly: false a composite that reports overlaps is decomposed and then united. Locked components are not flattened, decomposed or realigned: each is listed in skipped, and the others are repaired. Results on the ignore list are left alone unless `results` names them. A step is taken back when it leaves more problems than there were, when the masters would no longer interpolate or, with safeOnly, when the glyph would show another shape (a contour turned to its right direction may change what shows); with safeOnly the steps run again until nothing changes, at most four times. A locked glyph, a stale result, a fix audit.fix cannot carry out yet and a step that fails are skipped and left as they were → {applied: [{fix, glyph?, layer?, master?, command, params, checks?, changed?}], backups: [{glyph, layer, backup}], skipped: [{glyph?, layer?, check?, fix?, reason, takenBack?: \"faults\" | \"shape\" | \"blending\", held?: \"locked\" | \"components\" (outlines beside components, which only safeOnly: false changes)}], raised: [{glyph, check, label, before, after}] (of the profile's outline checks and those selected, each that finds more errors and warnings on the repaired layers of a glyph after its outline fixes than before, with both numbers; layers with components are not counted, and checks ignored for the glyph are left out), planned?: [{fix, glyph?, layer?, master?, command, params, results?, checks?, changed?}] (dryRun), remaining: the result document of the selected checks on the glyphs involved, and of the Font Info fixes' checks on the whole font, with each selected check that was not run again as skipped}",
            always,
            fix
        )
        .files(
            const {
                &[
                    FileParam::read("target").keywords(&["document"]),
                    FileParam::read("configFile"),
                    FileParam::write("output"),
                    FileParam::write("outputDir"),
                ]
            },
        )
        .writes_files(),
        cmd!(
            query "audit.profile.list",
            "List Audit Profiles",
            [],
            None,
            "{} the built-in profiles, then the open document's and the user's, each with the number of registered checks it runs (null when it cannot be resolved) and its store; a user profile hidden by a project profile with the same id is shadowed; default marks the profile audit.run uses when the call names none → {profiles: [{id, label, checks, builtIn, default, store: \"builtIn\" | \"project\" | \"user\", description?, shadowed?}], problems?: [text]}",
            always,
            profile_list
        ),
    ]
}

// ── Reading a selection ─────────────────────────────────────────────────────────────────────────

/// What one run examines, with which settings.
#[derive(Clone)]
pub struct Run {
    profile: String,
    /// The resolved profile, for its severity overrides.
    resolved: prof::Resolved,
    checks: Vec<&'static CheckSpec>,
    glyphs: Option<HashSet<String>>,
    masters: Option<HashSet<String>>,
    layers: Option<HashSet<String>>,
    config: Config,
    config_json: Value,
    min_severity: Severity,
    max_results: usize,
    include_passed: bool,
    include_ignored: bool,
    /// The call names its results by id, so a fix also reaches those on the ignore list.
    by_id: bool,
    network: bool,
    /// Glyph selection entries that matched nothing.
    warnings: Vec<String>,
    /// The check modules of the run.
    modules: crate::extensions::ModuleChecks,
    /// The layer reports of the document's kept run, reused where nothing they read changed.
    cache: Option<Arc<cache::LayerCache>>,
    /// Whether the run records layer reports for the next one: only a run on the open document.
    keeps_cache: bool,
    /// The font-wide facts of the target's first font, when they are known.
    surveyed: Option<Facts>,
    /// The glyph data of the font examined; `None` is the built-in database.
    data: Option<Arc<GlyphData>>,
}

/// A list of check ids and `prefix*` patterns. Each must match a registered check; a reference
/// checker's id, or a part of one, is replaced by the ids of the checks it names.
fn patterns(p: &Params, key: &str) -> Result<Vec<String>> {
    let Some(list) = p.opt_strings(key)? else { return Ok(Vec::new()) };
    if list.len() > MAX_PATTERNS {
        return Err(p.bad(format!("`{key}` holds {} entries; at most {MAX_PATTERNS} are allowed", list.len())));
    }
    let mut out = Vec::with_capacity(list.len());
    for pat in &list {
        if pat.is_empty() || pat.len() > MAX_PATTERN_LEN {
            return Err(p.bad(format!("`{key}`: a check id or pattern has 1 to {MAX_PATTERN_LEN} bytes")));
        }
        let found = audit::reference::expand(pat);
        if found.is_empty() {
            return Err(p.bad(format!("`{key}`: no check matches `{pat}` (a pattern is an id, a prefix followed by `*`, or a reference checker id)")));
        }
        out.extend(found);
    }
    out.sort_unstable();
    out.dedup();
    Ok(out)
}

/// A list of names, each one of `allowed`.
fn names_from<'a>(p: &Params<'a>, key: &str, allowed: &[&str]) -> Result<Option<Vec<&'a str>>> {
    let Some(list) = p.opt_strings(key)? else { return Ok(None) };
    if list.len() > MAX_PATTERNS {
        return Err(p.bad(format!("`{key}` holds {} entries; at most {MAX_PATTERNS} are allowed", list.len())));
    }
    if let Some(bad) = list.iter().find(|n| !allowed.contains(*n)) {
        return Err(p.bad(format!("`{key}`: `{bad}` is not one of {}", allowed.join(", "))));
    }
    Ok(Some(list))
}

/// The check group of an id: `check.<group>.<name>`.
fn group_of(id: &str) -> &str {
    id.strip_prefix("check.").and_then(|rest| rest.split('.').next()).unwrap_or("")
}

fn profile_param(p: &Params) -> Result<Option<Profile>> {
    match p.opt_str("profile")? {
        None => Ok(None),
        Some(id) => Profile::parse(id)
            .map(Some)
            .ok_or_else(|| p.bad(format!("there is no profile `{id}`: outlines, opentype, universal, strict or legibility"))),
    }
}

fn severity_param(p: &Params) -> Result<Severity> {
    match p.opt_str("minSeverity")? {
        None => Ok(Severity::Info),
        Some(s) => Severity::parse(s).ok_or_else(|| p.bad("`minSeverity` must be \"info\", \"warn\" or \"fail\"")),
    }
}

/// Ids that must each exist: masters of the font, or layers of some glyph.
fn id_set(p: &Params, key: &str, exists: impl Fn(&str) -> bool) -> Result<Option<HashSet<String>>> {
    if let Some(Value::Array(a)) = p.get(key)
        && a.len() > MAX_IDS
    {
        return Err(p.bad(format!("`{key}` holds {} ids; at most {MAX_IDS} are allowed", a.len())));
    }
    let Some(list) = p.opt_strings(key)? else { return Ok(None) };
    if let Some(missing) = list.iter().find(|id| !exists(id)) {
        return Err(p.bad(format!("`{key}`: there is no `{missing}`")));
    }
    Ok(Some(list.into_iter().map(str::to_string).collect()))
}

fn config_param(p: &Params) -> Result<(Config, Value)> {
    let mut config = Config::default();
    let Some(map) = p.opt_object("config")? else { return Ok((config, json!({}))) };
    let mut count = 0usize;
    for (check, values) in map {
        let Value::Object(values) = values else {
            return Err(p.bad(format!("`config.{check}` must be an object of threshold values")));
        };
        for (name, value) in values {
            count += 1;
            if count > MAX_CONFIG_ENTRIES {
                return Err(p.bad(format!("`config` sets more than {MAX_CONFIG_ENTRIES} thresholds")));
            }
            let v = value.as_f64().ok_or_else(|| p.bad(format!("`config.{check}.{name}` must be a number")))?;
            config.set(check, name, v).map_err(|e| p.bad(e))?;
        }
    }
    Ok((config, Value::Object(map.clone())))
}

/// The profile a run uses: the one named, else the document's default, else the application's,
/// else `universal`; resolved through the document's and the user's profiles.
fn resolve_profile(p: &Params, s: &Session, settings: &DocumentSettings) -> Result<(String, prof::Resolved, Option<String>)> {
    let (user, _) = super::audit_profiles::user_store(s);
    let (id, note) = match p.opt_str("profile")? {
        Some(id) => (id.to_string(), None),
        None => {
            let (id, _, note) = super::audit_profiles::default_profile(settings, &user);
            (id, note)
        }
    };
    let profiles = prof::Profiles { project: &settings.profiles, user: &user.profiles };
    let resolved = profiles.resolve(&id).map_err(|e| p.bad(e))?;
    Ok((id, resolved, note))
}

/// The check that runs a project's shaping test files.
const SHAPING_TESTS: &str = "check.layout.shapingRegression";
/// Most ids one warning lists.
const MAX_LISTED_IDS: usize = 20;

/// A warning for the entries of `include` that select nothing: a selection narrows the profile,
/// so a check the profile lacks does not run, nor does a check of a module that is not there.
fn not_held(profile: &str, resolved: &prof::Resolved, include: &[&str], modules: &crate::extensions::ModuleChecks) -> Vec<String> {
    let list = |ids: &[&str]| {
        let more = if ids.len() > MAX_LISTED_IDS { format!(" and {} more", ids.len() - MAX_LISTED_IDS) } else { String::new() };
        format!("{}{more}", ids.iter().take(MAX_LISTED_IDS).copied().collect::<Vec<_>>().join(", "))
    };
    let (of_modules, built_in): (Vec<&str>, Vec<&str>) = include.iter().copied().partition(|pat| crate::extensions::names_module_checks(pat));
    let outside: Vec<&str> = built_in.into_iter().filter(|pat| !resolved.checks.iter().any(|c| audit::matches_pattern(c.id, pat))).collect();
    let unknown: Vec<&str> = of_modules.into_iter().filter(|pat| !pat.ends_with('*') && !modules.may_run(pat)).collect();
    let mut out = Vec::new();
    if !outside.is_empty() {
        out.push(format!("the profile `{profile}` does not hold these checks, so they were not run: {}", list(&outside)));
    }
    if !unknown.is_empty() {
        out.push(format!("no check module of this run has these checks: {}", list(&unknown)));
    }
    out
}

/// Reads the selection keys shared by `audit.run` and `audit.fix`. `settings` are the target
/// source's audit settings (empty for compiled fonts): its profiles, default profile and
/// threshold overrides. A `configFile` adds to them: its shaping test folder is put into
/// `settings`' project values, so the run's checks see it.
fn read_run(p: &Params, s: &Session, font: &Font, settings: &mut DocumentSettings) -> Result<Run> {
    let (profile, resolved, note) = resolve_profile(p, s, settings)?;
    let file = audit_config_file::load(p)?.unwrap_or_default();
    let mut resolved = resolved;
    // As in the reference checker, what the call gives is used instead of the file's list.
    let include = if p.get("checks").is_some() { patterns(p, "checks")? } else { file.explicit };
    let exclude = if p.get("exclude").is_some() { patterns(p, "exclude")? } else { file.exclude };
    let include: Vec<&str> = include.iter().map(String::as_str).collect();
    let exclude: Vec<&str> = exclude.iter().map(String::as_str).collect();
    resolved.overrides.extend(file.overrides);
    // The call's own `values` stay above the file's folder.
    let given = p.get("values").and_then(|v| v.get("shapingTests")).is_some();
    if let Some(dir) = file.shaping_tests
        && !given
    {
        settings.values.insert("shapingTests".into(), prof::ProjectValue::Text(dir));
        // As in the reference checker, naming the folder is enough to run its tests.
        if let Some(spec) = audit::find(SHAPING_TESTS)
            && !resolved.checks.iter().any(|c| c.id == spec.id)
        {
            resolved.checks.push(spec);
        }
    }
    let groups = names_from(p, "groups", &GROUPS)?;
    let scopes = names_from(p, "scope", &SCOPES)?;
    let checks = resolved
        .checks
        .iter()
        .copied()
        .filter(|c| include.is_empty() || include.iter().any(|pat| audit::matches_pattern(c.id, pat)))
        .filter(|c| !exclude.iter().any(|pat| audit::matches_pattern(c.id, pat)))
        .filter(|c| groups.as_ref().is_none_or(|g| g.contains(&group_of(c.id))))
        .filter(|c| scopes.as_ref().is_none_or(|s| s.contains(&c.scope.row_scope())))
        .collect();
    let modules = if groups.as_ref().is_none_or(|g| g.contains(&crate::extensions::MODULE_CHECK_GROUP)) {
        crate::extensions::ModuleChecks::select(s.extensions(), &include, &exclude, scopes.as_deref(), &resolved)
    } else {
        crate::extensions::ModuleChecks::default()
    };
    let mut warnings: Vec<String> = note.into_iter().chain(file.warnings).collect();
    warnings.extend(not_held(&profile, &resolved, &include, &modules));
    let glyphs = glyph_param(p, font, &mut warnings)?;
    let masters = id_set(p, "masters", |id| font.master(id).is_ok())?;
    let layers = id_set(p, "layers", |id| font.glyphs.as_arcs().iter().any(|g| g.layers.iter().any(|l| l.id == id)))?;
    let (mut config, config_json) = config_param(p)?;
    // Profile thresholds, then the document's overrides, then the call's: the last set wins.
    let mut merged = resolved.config();
    for (check, values) in &settings.thresholds {
        for (name, v) in values {
            let _ = merged.set(check, name, *v);
        }
    }
    for (check, values) in &file.thresholds {
        for (name, v) in values {
            let _ = merged.set(check, name, *v);
        }
    }
    for c in CHECKS {
        for t in c.thresholds {
            if let Some(v) = config.get(c.id, t.name) {
                let _ = merged.set(c.id, t.name, v);
            }
        }
    }
    config = merged;
    let max =
        p.opt_int("maxResults", 0, MAX_MAX_RESULTS)?.map_or(audit::DEFAULT_MAX_RESULTS, |n| usize::try_from(n).unwrap_or(audit::DEFAULT_MAX_RESULTS));
    Ok(Run {
        profile,
        resolved,
        checks,
        glyphs,
        masters,
        layers,
        config,
        config_json,
        min_severity: severity_param(p)?,
        max_results: max,
        include_passed: p.bool_or("includePassed", false)?,
        include_ignored: p.bool_or("includeIgnored", false)?,
        by_id: false,
        network: p.bool_or("network", false)? && !file.skip_network,
        warnings,
        modules,
        cache: None,
        keeps_cache: false,
        surveyed: None,
        data: s.glyph_data().ok(),
    })
}

/// `glyphs` (a list of selection entries) and `glyphFile` (a path to a file of them), read with
/// the glyph selection syntax; entries that match nothing become warnings. `skipGlyphs` (glyph
/// names) leaves glyphs out of the selection, or out of all glyphs when there is none
/// ([`selection_param`] is the selection alone).
pub(super) fn glyph_param(p: &Params, font: &Font, warnings: &mut Vec<String>) -> Result<Option<HashSet<String>>> {
    let mut selected = selection_param(p, font, warnings)?;
    let skip = p.opt_strings("skipGlyphs")?.unwrap_or_default();
    if skip.len() > glyphcraft_model::MAX_GLYPHS {
        return Err(p.bad(format!("`skipGlyphs` holds {} names; at most {} are allowed", skip.len(), glyphcraft_model::MAX_GLYPHS)));
    }
    if !skip.is_empty() {
        let mut chosen = selected.take().unwrap_or_else(|| font.glyphs.as_arcs().iter().map(|g| g.name.clone()).collect());
        for name in skip {
            chosen.remove(name);
        }
        selected = Some(chosen);
    }
    Ok(selected)
}

pub(super) fn selection_param(p: &Params, font: &Font, warnings: &mut Vec<String>) -> Result<Option<HashSet<String>>> {
    let mut entries: Vec<String> = Vec::new();
    match p.get("glyphs") {
        None => {}
        Some(Value::String(s)) => entries.push(s.clone()),
        Some(Value::Array(a)) if a.len() > glyphcraft_model::MAX_GLYPHS => {
            return Err(p.bad(format!("`glyphs` holds {} entries; at most {} are allowed", a.len(), glyphcraft_model::MAX_GLYPHS)));
        }
        Some(_) => entries.extend(p.strings("glyphs")?.into_iter().map(str::to_string)),
    }
    if let Some(path) = p.opt_str("glyphFile")? {
        entries.extend(super::glyph_selector::file_items(&read_glyph_file(std::path::Path::new(path))?));
    }
    if p.get("glyphs").is_none() && p.get("glyphFile").is_none() {
        return Ok(None);
    }
    let refs: Vec<&str> = entries.iter().map(String::as_str).collect();
    let rules = Rules { cid_or_index: true, ..Rules::WARN.with_name_ranges() };
    let (names, unknown) = names_in(font, &refs, rules).map_err(|why| p.bad(format!("the glyph selection: {why}")))?;
    warnings.extend(unknown_warnings(&unknown));
    Ok(Some(names.into_iter().collect()))
}

/// Largest glyph list file read, in bytes.
const MAX_GLYPH_FILE: u64 = 16 << 20;

fn read_glyph_file(path: &std::path::Path) -> Result<String> {
    use std::io::Read as _;
    if let Some(bytes) = glyphcraft_format::output::held(path) {
        if bytes.len() as u64 > MAX_GLYPH_FILE {
            return Err(EngineError::Input(format!("the glyph list {} is larger than {MAX_GLYPH_FILE} bytes", path.display())));
        }
        return String::from_utf8(bytes)
            .map_err(|_| EngineError::Input(format!("cannot read the glyph list {}: it is not UTF-8 text", path.display())));
    }
    let mut text = String::new();
    crate::file_access::open(path)
        .and_then(|f| f.take(MAX_GLYPH_FILE + 1).read_to_string(&mut text))
        .map_err(|e| EngineError::Input(format!("cannot read the glyph list {}: {e}", path.display())))?;
    if text.len() as u64 > MAX_GLYPH_FILE {
        return Err(EngineError::Input(format!("the glyph list {} is larger than {MAX_GLYPH_FILE} bytes", path.display())));
    }
    Ok(text)
}

// ── Running the checks ──────────────────────────────────────────────────────────────────────────

fn is_backup(l: &Layer) -> bool {
    !l.is_master_layer() && l.info.attrs.is_empty()
}

/// One finding with where it sorts: font, glyph and layer positions.
pub struct Hit {
    finding: Finding,
    /// The font's index in the target's font list.
    font: usize,
    glyph: usize,
    layer: usize,
    master: String,
    /// On the target source's ignore list.
    ignored: bool,
    /// The reason and the date of its entry there.
    why: Option<Box<(Option<String>, Option<String>)>>,
}

/// What one run found.
#[derive(Default)]
pub struct Examined {
    hits: Vec<Hit>,
    tally: audit::run::Tally,
    modules: crate::extensions::ModuleRun,
    /// The layer reports of the target's first font, for the next run.
    cache: cache::LayerCache,
}

/// The layers a run examines, in font order.
fn layers_of<'f>(font: &'f Font, run: &Run) -> Vec<(usize, &'f Arc<Glyph>, usize, &'f Layer)> {
    let mut out = Vec::new();
    for (gi, g) in audit::run::chosen_glyphs(font, run.glyphs.as_ref()) {
        for (li, l) in g.layers.iter().enumerate() {
            let chosen = match &run.layers {
                Some(set) => set.contains(&l.id),
                None => !is_backup(l),
            };
            if chosen && run.masters.as_ref().is_none_or(|set| set.contains(&l.master)) {
                out.push((gi, g, li, l));
            }
        }
    }
    out
}

/// Where a font's findings sort: glyph index by name, and glyph, layer and master by
/// `(glyph, layer)`.
#[derive(Default)]
pub struct Places {
    glyphs: HashMap<String, usize>,
    layers: HashMap<(String, String), (usize, String)>,
}

impl Places {
    /// Adds the place of the glyph `name` of `font` and those of its layers.
    fn note(&mut self, font: &Font, name: &str) {
        if self.glyphs.contains_key(name) {
            return;
        }
        if let Some((at, glyph)) = font.glyphs.position(name).and_then(|at| Some((at, font.glyphs.as_arcs().get(at)?))) {
            self.add(at, glyph);
        }
    }

    fn add(&mut self, at: usize, glyph: &Glyph) {
        self.glyphs.insert(glyph.name.clone(), at);
        for (li, l) in glyph.layers.iter().enumerate() {
            self.layers.entry((glyph.name.clone(), l.id.clone())).or_insert_with(|| (li, l.master.clone()));
        }
    }
}

/// The audit context of `font`, the font at `fi` in the target.
fn context_of<'f>(font: &'f Font, fi: usize, run: &Run) -> AuditContext<'f> {
    match run.surveyed.filter(|_| fi == 0) {
        Some(facts) => context(font, facts),
        None => AuditContext::new(font),
    }
}

/// Runs the layer, glyph and source checks of `run` on `font`, the font at `fi` in the target.
fn examine_font(font: &Font, fi: usize, run: &Run, facts: &audit::run::Facts, ex: &mut Examined, raw: &mut Raw) {
    let layer_checks = start_font(font, fi, run, facts, ex, raw);
    let chosen = layers_of(font, run);
    let ctx = context_of(font, fi, run).with_glyf_outlines(facts.glyf_outlines).with_layers_named(run.layers.is_some());
    examine_layers(&ctx, fi, run, &layer_checks, &chosen, ex, raw);
    if work::cancelled() {
        return;
    }
    examine_rest(font, fi, run, facts, ex, raw);
}

/// Before a font's layers: records where its glyphs and layers sort and returns the layer checks whose
/// preconditions hold, counting the others as skipped.
fn start_font(font: &Font, fi: usize, run: &Run, facts: &audit::run::Facts, ex: &mut Examined, raw: &mut Raw) -> Vec<&'static CheckSpec> {
    let mut layer_checks = Vec::new();
    for &c in run.checks.iter().filter(|c| c.scope == CheckScope::Layer) {
        match audit::run::unmet(c, facts, None) {
            Some(reason) => ex.tally.skip(c.id, reason),
            None => layer_checks.push(c),
        }
    }
    // For the open document [`Raw::take_on`] does that as findings come. A file's glyphs are not at hand for the findings of its
    // tables, which stand under the same number.
    if !run.keeps_cache {
        // Every layer, not only those the layer checks examine: a glyph check's finding names one too.
        let place = raw.places.entry(fi).or_default();
        font.glyphs.as_arcs().iter().enumerate().for_each(|(at, glyph)| place.add(at, glyph));
    }
    layer_checks
}

/// Runs the layer checks and the check modules on `chosen`, a stretch of [`layers_of`] of the
/// font of `ctx`. It stops early when the work is cancelled; what it examined is then of no use.
fn examine_layers(
    ctx: &AuditContext<'_>,
    fi: usize,
    run: &Run,
    layer_checks: &[&'static CheckSpec],
    chosen: &[(usize, &Arc<Glyph>, usize, &Layer)],
    ex: &mut Examined,
    raw: &mut Raw,
) {
    let font = ctx.font;
    if !layer_checks.is_empty() {
        // Only the open document (the first and only font of its target) keeps a cache.
        let keeps = run.keeps_cache && fi == 0;
        let cached = run.cache.as_deref().filter(|c| keeps && c.key_matches(ctx, run, layer_checks));
        if keeps {
            ex.cache.start(ctx, run, layer_checks);
        }
        work::plan(chosen.len());
        for (_, g, _, layer) in chosen {
            if work::cancelled() {
                return;
            }
            let kept = cached.and_then(|c| c.reports(ctx, g)).and_then(|r| r.iter().find(|(id, _)| *id == layer.id)).map(|(_, r)| Arc::clone(r));
            let report = kept.unwrap_or_else(|| Arc::new(audit::audit_layer(ctx, g, layer, layer_checks, &run.config)));
            if keeps {
                ex.cache.record(font, g, &layer.id, &report);
            }
            ex.tally.absorb(layer_checks, Arc::unwrap_or_clone(report));
            raw.take_on(font, fi, &mut ex.tally.findings, run);
            work::advance(1, "layers");
        }
    }
    if run.modules.reads_layers() {
        work::plan(chosen.len());
        for (_, g, _, layer) in chosen {
            if work::cancelled() {
                return;
            }
            run.modules.run_layer(font, g, layer, &mut ex.modules, &mut ex.tally.findings);
            raw.take_on(font, fi, &mut ex.tally.findings, run);
            work::advance(1, "check modules");
        }
        ex.tally.truncated = ex.tally.truncated.saturating_add(std::mem::take(&mut ex.modules.truncated));
    }
}

/// Runs the glyph and source checks of `run` on `font`.
fn examine_rest(font: &Font, fi: usize, run: &Run, facts: &audit::run::Facts, ex: &mut Examined, raw: &mut Raw) {
    let ctx = context_of(font, fi, run).with_glyf_outlines(facts.glyf_outlines);
    let services = EngineServices::with_glyph_data(run.data.clone());
    audit::run::run_glyphs(&ctx, &services, &run.checks, &run.config, facts, run.glyphs.as_ref(), &mut ex.tally);
    audit::run::run_source(&ctx, &services, &run.checks, &run.config, facts, &mut ex.tally);
    if facts.source {
        run.modules.run_source(font, &mut ex.modules, &mut ex.tally.findings);
        ex.tally.truncated = ex.tally.truncated.saturating_add(std::mem::take(&mut ex.modules.truncated));
    }
    raw.take_on(font, fi, &mut ex.tally.findings, run);
}

/// The audit context of the compiled font `b`, called `id`, with the target source's project values.
fn binary_ctx<'a>(
    b: &'a Bin,
    id: &'a str,
    values: &'a BTreeMap<String, prof::ProjectValue>,
    services: &'a EngineServices,
) -> std::result::Result<audit::BinaryCtx<'a>, String> {
    let mut ctx = audit::BinaryCtx::new(id, &b.bytes, b.face, services)?.with_values(values);
    ctx.source = b.map.as_ref();
    Ok(match &b.path {
        Some(path) => ctx.with_file(path.clone(), b.size),
        None => ctx,
    })
}

/// Runs the binary checks on each compiled font that has the outlines they need and the family
/// checks on all such fonts, with the target source's project values.
#[allow(clippy::too_many_arguments)]
fn examine_binaries(
    bins: &[Bin],
    ids: &[String],
    values: &BTreeMap<String, prof::ProjectValue>,
    run: &Run,
    facts: &audit::run::Facts,
    ex: &mut Examined,
    raw: &mut Raw,
    beside: Option<&str>,
) {
    let services = EngineServices::beside(beside);
    let id_of = |b: &Bin| ids.get(b.font).map_or("", String::as_str);
    let mut ctxs = Vec::with_capacity(bins.len());
    let mut at = Vec::with_capacity(bins.len());
    for b in bins {
        let id = id_of(b);
        match binary_ctx(b, id, values, &services) {
            Ok(ctx) => {
                ctxs.push(ctx);
                at.push(b);
            }
            Err(e) => {
                ex.tally.notes.push(format!("{id}: {e}"));
                for c in b.reads.select(&run.checks).into_iter().filter(|c| c.scope == CheckScope::Binary) {
                    ex.tally.skip(c.id, e.clone());
                }
            }
        }
    }
    for (ctx, b) in ctxs.iter().zip(&at) {
        audit::run::run_binary(ctx, &b.reads.select(&run.checks), &run.config, facts, &mut ex.tally);
        raw.take(b.font, &mut ex.tally.findings, run);
    }
    if at.iter().all(|b| b.reads == Reads::Every) {
        audit::run::run_family(&ctxs, &services, &run.checks, &run.config, facts, &mut ex.tally);
    } else {
        // An instance compiled twice is one member of the family, in the format the check reads.
        for reads in [Reads::TrueType, Reads::Cff] {
            let checks: Vec<&'static CheckSpec> = reads.select(&run.checks).into_iter().filter(|c| c.scope == CheckScope::Family).collect();
            if checks.is_empty() {
                continue;
            }
            let members: Vec<audit::BinaryCtx<'_>> = at
                .iter()
                .filter(|b| b.reads == Reads::Every || b.reads == reads)
                .filter_map(|&b| binary_ctx(b, id_of(b), values, &services).ok())
                .collect();
            audit::run::run_family(&members, &services, &checks, &run.config, facts, &mut ex.tally);
        }
    }
    raw.take(usize::MAX, &mut ex.tally.findings, run);
    // A check module reads each instance once, as TrueType.
    let fonts: Vec<crate::extensions::ModuleFont<'_>> = bins
        .iter()
        .filter(|b| b.reads != Reads::Cff)
        .map(|b| crate::extensions::ModuleFont { font: b.font, id: ids.get(b.font).map_or("", String::as_str), bytes: &b.bytes, face: b.face })
        .collect();
    raw.take_from(run, |held| run.modules.run_fonts(&fonts, &mut ex.modules, held));
    ex.tally.truncated = ex.tally.truncated.saturating_add(std::mem::take(&mut ex.modules.truncated));
}

/// The hit of `f`, a finding on the font at `font` whose glyphs and layers sort as `place` says.
fn hit_of(f: Finding, font: usize, place: Option<&Places>) -> Hit {
    let glyph = place.and_then(|p| p.glyphs.get(&f.location.glyph)).copied().unwrap_or(0);
    let (layer, master) = place
        .and_then(|p| p.layers.get(&(f.location.glyph.clone(), f.location.layer.clone())))
        .cloned()
        .unwrap_or_else(|| (0, f.location.master.clone().unwrap_or_default()));
    Hit { finding: f, font, glyph, layer, master, ignored: false, why: None }
}

/// Runs the layer checks of `run` on the open document only: what `audit.fix` repairs and
/// re-checks. Results on the document's ignore list are marked. It stops early when the work is
/// cancelled: the caller asks and drops the result.
fn examine(font: &Font, run: &Run, cap: bool) -> Examined {
    let mut ex = Examined::default();
    let mut raw = Raw::new(&DocumentSettings::read(font).0.ignored, cap);
    let facts = audit::run::Facts { source: true, variable: font.masters.len() > 1, network: run.network, ..Default::default() };
    let layer_run = Run {
        checks: run.checks.iter().copied().filter(|c| c.scope == CheckScope::Layer).collect(),
        modules: crate::extensions::ModuleChecks::default(),
        ..run.clone()
    };
    examine_font(font, 0, &layer_run, &facts, &mut ex, &mut raw);
    raw.finish(run, &mut ex);
    no_blending_repairs(font, 0, run, &mut ex.hits);
    ex
}

/// Uniting paths gives a master other nodes. Where only some masters of a glyph have segments on top of each other,
/// `audit.fix` takes the union back because the masters would no longer interpolate, so no repair is offered there.
fn no_blending_repairs(font: &Font, fi: usize, run: &Run, hits: &mut [Hit]) {
    const CHECK: &str = "check.outlines.overlappingSegments";
    if font.masters.len() < 2 {
        return;
    }
    let Some(spec) = CHECKS.iter().find(|spec| spec.id == CHECK) else { return };
    let ctx = context_of(font, fi, run);
    let mut known: HashMap<String, bool> = HashMap::new();
    for hit in hits.iter_mut().filter(|hit| hit.font == fi && hit.finding.check == CHECK && hit.finding.fix.is_some()) {
        let Some(glyph) = font.glyph(&hit.finding.location.glyph) else { continue };
        let everywhere = *known.entry(glyph.name.to_string()).or_insert_with(|| {
            let mut masters = font.masters.iter().filter_map(|master| glyph.layer(&master.id));
            masters.all(|layer| !audit::audit_layer(&ctx, glyph, layer, &[spec], &run.config).findings.is_empty())
        });
        if !everywhere {
            hit.finding.fix = None;
        }
    }
}

// ── Targets ─────────────────────────────────────────────────────────────────────────────────────

/// A compiled font of the target: a file, a face of a collection, or an instance compiled in
/// memory from a source.
pub struct Bin {
    /// Index in the target's font list.
    font: usize,
    /// The sfnt (after any WOFF unwrapping), or the whole collection; the faces of one
    /// collection share it.
    bytes: Arc<[u8]>,
    face: u32,
    path: Option<String>,
    size: u64,
    map: Option<audit::SourceMap>,
    reads: Reads,
}

/// Which checks read a compiled font of the target. An instance of a source is there once per
/// outline format the selected checks need, and each check reads one of them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reads {
    /// Every check: a file.
    Every,
    /// The checks that do not need CFF outlines: an instance compiled as TrueType.
    TrueType,
    /// The checks that need CFF outlines: an instance compiled as CFF.
    Cff,
}

impl Reads {
    /// The checks of `checks` that read such a font.
    fn select(self, checks: &[&'static CheckSpec]) -> Vec<&'static CheckSpec> {
        let reads = |c: &CheckSpec| match self {
            Reads::Every => true,
            Reads::TrueType => !audit::run::needs_cff(c),
            Reads::Cff => audit::run::needs_cff(c),
        };
        checks.iter().copied().filter(|c| reads(c)).collect()
    }
}

/// A font the layer, glyph and source checks read: a source, or a compiled font decoded.
pub struct Src {
    font: usize,
    model: Arc<Font>,
    /// A source (true) or a decoded compiled font.
    source: bool,
    /// A compiled font whose outlines were decoded from its `glyf` table.
    glyf: bool,
    /// The included files changed in the open document and not written yet.
    include_texts: glyphcraft_fea::IncludeTexts,
}

/// What a run examines.
#[derive(Default)]
pub struct Target {
    /// `source`, `binary` or `family`.
    kind: &'static str,
    path: Option<String>,
    /// One entry per font: `{id, name, path, instance, format}`.
    fonts: Vec<Value>,
    srcs: Vec<Src>,
    bins: Vec<Bin>,
    /// The first source's audit settings: profiles, thresholds, project values, ignore list.
    settings: DocumentSettings,
    /// The open document's title and revision, for a document target.
    document: Option<Value>,
    notes: Vec<String>,
    /// Bytes of the compiled font files read so far, as read and unwrapped.
    bytes_read: u64,
    /// Glyphs decoded from compiled fonts so far.
    glyphs_decoded: usize,
}

impl Target {
    fn add_font(&mut self, name: &str, path: Option<&str>, instance: Option<&str>, format: &str) -> usize {
        let i = self.fonts.len();
        self.fonts.push(json!({"id": format!("f{i}"), "name": name, "path": path, "instance": instance, "format": format}));
        i
    }

    fn ids(&self) -> Vec<String> {
        (0..self.fonts.len()).map(|i| format!("f{i}")).collect()
    }

    /// The file whose folder paths in the project values start from: the values are the first source's.
    fn beside(&self) -> Option<&str> {
        let first = self.srcs.first().map(|s| s.font).or_else(|| self.bins.first().map(|b| b.font));
        first.and_then(|i| self.fonts.get(i)).and_then(|f| f.get("path")).and_then(Value::as_str)
    }
}

/// The open document as a target.
fn document_target_of(doc: &DocState) -> Target {
    let mut t = Target { kind: "source", path: doc.path.as_ref().map(|p| p.to_string_lossy().into_owned()), ..Target::default() };
    let i = t.add_font(&doc.font.family_name, t.path.clone().as_deref(), None, "source");
    t.srcs.push(Src { font: i, model: doc.font.clone(), source: true, glyf: false, include_texts: doc.changed_includes().clone() });
    t.settings = DocumentSettings::read(&doc.font).0;
    t.document = Some(json!({"title": doc.title, "revision": doc.revision}));
    t
}

/// The paths of `target`: one text or a list.
fn target_paths(p: &Params) -> Result<Option<Vec<String>>> {
    match p.get("target") {
        None => Ok(None),
        Some(Value::String(s)) if s == "document" => Ok(None),
        Some(Value::String(s)) => Ok(Some(vec![s.clone()])),
        Some(Value::Array(a)) if a.is_empty() || a.len() > audit::run::MAX_TARGET_FONTS => {
            Err(p.bad(format!("`target` lists 1 to {} paths", audit::run::MAX_TARGET_FONTS)))
        }
        Some(Value::Array(_)) => Ok(Some(p.strings("target")?.into_iter().map(str::to_string).collect())),
        Some(_) => Err(p.bad("`target` is \"document\", a path or a list of paths")),
    }
}

/// Reads the files of a path target. A folder that is not a source package contributes the
/// compiled fonts directly inside it.
fn load_paths(paths: &[String]) -> Result<Target> {
    use std::path::Path;
    let mut t = Target::default();
    let mut files: Vec<std::path::PathBuf> = Vec::new();
    for raw in paths {
        let path = Path::new(raw);
        let package = crate::io::is_source_folder(path);
        if crate::io::is_folder(path) && !package {
            let mut entries: Vec<std::path::PathBuf> = Vec::new();
            let too_many = || EngineError::Input(format!("the folder {raw} holds more than {MAX_FOLDER_ENTRIES} entries"));
            if glyphcraft_format::output::held_dir(path) {
                let folder = glyphcraft_format::output::absolute(path).unwrap_or_else(|_| path.to_path_buf());
                let held = glyphcraft_format::output::held_files(Some(path)).into_iter().map(|(file, _)| file);
                entries.extend(held.filter(|file| file.parent() == Some(folder.as_path())));
                if entries.len() > MAX_FOLDER_ENTRIES {
                    return Err(too_many());
                }
            } else {
                for e in crate::file_access::read_dir(path).map_err(|e| EngineError::Input(format!("cannot read the folder {raw}: {e}")))? {
                    let Ok(e) = e else { continue };
                    if entries.len() >= MAX_FOLDER_ENTRIES {
                        return Err(too_many());
                    }
                    entries.push(e.path());
                }
            }
            entries.sort();
            let before = files.len();
            let mut skipped = 0usize;
            for e in entries {
                // The entry itself, links followed, must lie in the read root: the check on the
                // folder does not cover a link inside it. One that does not is skipped with a note,
                // so the rest of the folder is still audited.
                if let Err(err) = crate::file_access::check_read(&e) {
                    skipped += 1;
                    if skipped <= MAX_SKIP_NOTES {
                        t.notes.push(format!("skipped {}: {err}", e.display()));
                    }
                    continue;
                }
                if crate::io::is_file(&e) && starts_as_font(&e) {
                    files.push(e);
                }
                if files.len() > audit::run::MAX_TARGET_FONTS {
                    return Err(EngineError::Input(format!("{raw} holds more than {} fonts", audit::run::MAX_TARGET_FONTS)));
                }
            }
            if skipped > MAX_SKIP_NOTES {
                t.notes.push(format!(
                    "skipped {} {entries} of {raw} outside the read root",
                    skipped - MAX_SKIP_NOTES,
                    entries = glyphcraft_model::noun(skipped - MAX_SKIP_NOTES, "more entry", "more entries")
                ));
            }
            if files.len() == before {
                t.notes.push(format!("the folder {raw} holds no compiled fonts"));
            }
        } else {
            files.push(path.to_path_buf());
        }
    }
    if files.is_empty() {
        return Err(EngineError::Input("the target holds no fonts or sources".into()));
    }
    for path in &files {
        load_one(path, &mut t)?;
        if t.fonts.len() > audit::run::MAX_TARGET_FONTS {
            return Err(EngineError::Input(format!("the target holds more than {} fonts", audit::run::MAX_TARGET_FONTS)));
        }
    }
    let first_source = t.srcs.iter().find(|s| s.source).map(|s| s.model.clone());
    if let Some(font) = first_source {
        t.settings = DocumentSettings::read(&font).0;
    }
    t.path = paths.first().filter(|_| paths.len() == 1).cloned();
    t.kind = match (t.fonts.len(), t.srcs.iter().any(|s| s.source)) {
        (1, true) => "source",
        (1, false) => "binary",
        _ => "family",
    };
    Ok(t)
}

/// Adds one file of a path target: each face of a compiled font, or a source.
fn load_one(path: &std::path::Path, t: &mut Target) -> Result<()> {
    let text = path.to_string_lossy().into_owned();
    // A file in the memory store counts as a file of its size.
    let held = glyphcraft_format::output::held(path).map(|b| b.len() as u64);
    if let Some(len) = held.or_else(|| std::fs::metadata(path).ok().filter(std::fs::Metadata::is_file).map(|m| m.len())) {
        charge_bytes(t, len, &text)?;
        let input = super::file_io::read_input(path)?;
        if input.kind.is_font() {
            let size = input.bytes.len() as u64;
            // A WOFF or WOFF2 states the size of the font it wraps; one that would take the run
            // past its byte limit is refused before any table is inflated.
            if let Some(declared) = declared_sfnt_size(&input.bytes) {
                over_limit(t.bytes_read.saturating_add(declared), &text)?;
            }
            let unwrapped = match glyphcraft_container::to_sfnt(&input.bytes).map_err(|e| EngineError::Input(format!("cannot read {text}: {e}")))? {
                std::borrow::Cow::Borrowed(_) => None,
                std::borrow::Cow::Owned(sfnt) => Some(sfnt),
            };
            let sfnt: Arc<[u8]> = match unwrapped {
                Some(sfnt) => {
                    charge_bytes(t, sfnt.len() as u64, &text)?;
                    sfnt.into()
                }
                None => input.bytes.into(),
            };
            let faces = audit::export::face_count(&sfnt).map_err(|e| EngineError::Input(format!("cannot read {text}: {e}")))?;
            let faces = faces.min(u32::try_from(audit::run::MAX_TARGET_FONTS).unwrap_or(u32::MAX));
            for face in 0..faces {
                let glyphs = face_glyph_count(&sfnt, face);
                t.glyphs_decoded = t.glyphs_decoded.saturating_add(glyphs);
                if t.glyphs_decoded > MAX_RUN_GLYPHS {
                    return Err(EngineError::Input(format!(
                        "{text}: the target's compiled fonts hold more than {MAX_RUN_GLYPHS} glyphs; audit fewer fonts at a time"
                    )));
                }
                let decoded = glyphcraft_decompile::decompile(&sfnt, Some(face));
                let (model, warnings) = match decoded {
                    Ok(d) => (Some(d.font), d.warnings),
                    Err(e) => (None, vec![format!("its outlines cannot be decoded, so the outline checks skip it: {e}")]),
                };
                let name = model.as_ref().map_or_else(|| file_stem(path), |m| m.family_name.clone());
                let i = t.add_font(&name, Some(&text), None, input.kind.name());
                t.notes.extend(warnings.into_iter().take(MAX_NOTES_PER_FONT).map(|w| format!("f{i}: {w}")));
                if let Some(model) = model {
                    let glyf = skrifa::FontRef::from_index(&sfnt, face).is_ok_and(|f| f.table_data(skrifa::raw::types::Tag::new(b"glyf")).is_some());
                    t.srcs.push(Src { font: i, model: Arc::new(model), source: false, glyf, include_texts: Default::default() });
                }
                t.bins.push(Bin { font: i, bytes: Arc::clone(&sfnt), face, path: Some(text.clone()), size, map: None, reads: Reads::Every });
            }
            return Ok(());
        }
    }
    let (font, warnings) = crate::io::open(path, None)?;
    let i = t.add_font(&font.family_name, Some(&text), None, "source");
    t.notes.extend(warnings.into_iter().take(MAX_NOTES_PER_FONT).map(|w| format!("f{i}: {w}")));
    t.srcs.push(Src { font: i, model: Arc::new(font), source: true, glyf: false, include_texts: Default::default() });
    Ok(())
}

/// Most decoding warnings kept per font.
const MAX_NOTES_PER_FONT: usize = 5;
/// Most notes on folder entries skipped because they lie outside the read root.
const MAX_SKIP_NOTES: usize = 64;
/// Most entries of a folder target looked at.
const MAX_FOLDER_ENTRIES: usize = 4096;
/// Most bytes the files of one path target hold in memory, compiled fonts counted as read and
/// again unwrapped from WOFF.
const MAX_RUN_BYTES: u64 = 1 << 30;
/// Most glyphs decoded from the compiled fonts of one path target.
const MAX_RUN_GLYPHS: usize = 1 << 19;

/// Counts `len` more bytes read for `t`, refused past [`MAX_RUN_BYTES`].
fn charge_bytes(t: &mut Target, len: u64, text: &str) -> Result<()> {
    t.bytes_read = t.bytes_read.saturating_add(len);
    over_limit(t.bytes_read, text)
}

/// Refuses a run that would hold `total` bytes, past [`MAX_RUN_BYTES`].
fn over_limit(total: u64, text: &str) -> Result<()> {
    if total > MAX_RUN_BYTES {
        return Err(EngineError::Input(format!("{text}: the target's files hold more than {MAX_RUN_BYTES} bytes; audit fewer fonts at a time")));
    }
    Ok(())
}

/// The size of the font a WOFF or WOFF2 file says it wraps (`totalSfntSize`, at the same offset
/// in both headers); `None` for other files.
fn declared_sfnt_size(bytes: &[u8]) -> Option<u64> {
    use glyphcraft_container::Kind;
    if !matches!(glyphcraft_container::sniff(bytes), Some(Kind::Woff | Kind::Woff2)) {
        return None;
    }
    let field: [u8; 4] = bytes.get(16..20)?.try_into().ok()?;
    Some(u64::from(u32::from_be_bytes(field)))
}

/// The glyph count of face `face` of `sfnt` (0 when it cannot be read).
fn face_glyph_count(sfnt: &[u8], face: u32) -> usize {
    use skrifa::raw::TableProvider as _;
    skrifa::FontRef::from_index(sfnt, face).ok().and_then(|f| f.maxp().ok()).map_or(0, |m| usize::from(m.num_glyphs()))
}

fn file_stem(path: &std::path::Path) -> String {
    path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Compiles each source of the target in memory for the binary and family checks: as TrueType, and
/// as CFF for the checks that need it. A format no selected check reads is not compiled.
fn compile_sources(t: &mut Target, run: &Run, ex: &mut Examined) {
    use glyphcraft_compile::Flavour;
    let cff = run.checks.iter().any(|c| audit::run::needs_cff(c));
    let truetype = run.modules.reads_fonts()
        || run.checks.iter().any(|c| matches!(c.scope, CheckScope::Binary | CheckScope::Family) && !audit::run::needs_cff(c));
    let flavours: Vec<Flavour> =
        [(truetype, Flavour::TrueType), (cff, Flavour::Cff)].into_iter().filter(|(wanted, _)| *wanted).map(|(_, flavour)| flavour).collect();
    if flavours.is_empty() {
        return;
    }
    let path = |i: usize| t.fonts.get(i).and_then(|f| f.get("path")).and_then(Value::as_str).map(std::path::PathBuf::from);
    let options = |s: &Src| super::compile::source_options(path(s.font).as_deref(), &s.include_texts);
    let sources: Vec<(Arc<Font>, glyphcraft_compile::Options)> = t.srcs.iter().filter(|s| s.source).map(|s| (s.model.clone(), options(s))).collect();
    for (font, options) in sources {
        let (instances, notes) = EngineServices::with_glyph_data(run.data.clone()).compile_all(&font, &options, &flavours);
        t.notes.extend(notes);
        for flavour in &flavours {
            let (reads, reason) = match flavour {
                Flavour::TrueType => (Reads::TrueType, "no instance of the source could be compiled"),
                Flavour::Cff => (Reads::Cff, "no instance of the source could be compiled as CFF"),
            };
            if !instances.iter().any(|i| reads_of(i.format) == reads) {
                for c in reads.select(&run.checks).into_iter().filter(|c| c.scope == CheckScope::Binary) {
                    ex.tally.skip(c.id, reason);
                }
            }
        }
        for inst in instances {
            if t.fonts.len() >= audit::run::MAX_TARGET_FONTS {
                t.notes.push(format!("the run reads at most {} fonts; further instances were not compiled", audit::run::MAX_TARGET_FONTS));
                return;
            }
            let instance = inst.map.instance.clone();
            let i = t.add_font(&inst.name, None, Some(instance.as_deref().unwrap_or(&inst.name)), inst.format);
            let size = inst.bytes.len() as u64;
            let reads = reads_of(inst.format);
            t.bins.push(Bin { font: i, bytes: inst.bytes.into(), face: 0, path: None, size, map: Some(inst.map), reads });
        }
    }
}

/// Which checks read an instance compiled in memory in `format`.
fn reads_of(format: &str) -> Reads {
    if format == super::audit_services::CFF_FORMAT { Reads::Cff } else { Reads::TrueType }
}

/// Runs every check of `run` on `t`, with the result cap when `cap` is set. It stops early when the
/// work is cancelled: the caller asks and drops the result.
fn examine_target(t: &mut Target, run: &Run, cap: bool) -> Examined {
    let mut ex = Examined::default();
    // Compiling, the glyph and source checks, and the binary and family checks.
    const STAGES: usize = 3;
    work::plan(STAGES);
    compile_sources(t, run, &mut ex);
    work::advance(1, "compiling");
    let mut raw = Raw::new(&t.settings.ignored, cap);
    let values = t.settings.values.keys().cloned().collect();
    let facts = |src: &Src| audit::run::Facts {
        source: src.source,
        variable: src.model.masters.len() > 1,
        glyf_outlines: src.glyf,
        network: run.network,
        values: BTreeSet::clone(&values),
    };
    for src in &t.srcs {
        if work::cancelled() {
            return ex;
        }
        examine_font(&src.model, src.font, run, &facts(src), &mut ex, &mut raw);
    }
    work::advance(1, "source checks");
    if work::cancelled() {
        return ex;
    }
    let base = audit::run::Facts { network: run.network, values: values.clone(), ..Default::default() };
    examine_binaries(&t.bins, &t.ids(), &t.settings.values, run, &base, &mut ex, &mut raw, t.beside());
    work::advance(1, "binary checks");
    raw.finish(run, &mut ex);
    for src in &t.srcs {
        no_blending_repairs(&src.model, src.font, run, &mut ex.hits);
    }
    t.notes.append(&mut ex.tally.notes);
    ex
}

// ── The result document ─────────────────────────────────────────────────────────────────────────

/// How a result names itself to `audit.fix`.
#[derive(Clone, Copy, PartialEq)]
enum FixParams<'a> {
    /// `{results: [id]}`: the document is kept for `audit.fix`.
    ById,
    /// `{profile, checks, glyphs, layers}`: the document is not kept.
    BySelection,
    /// `{target, profile, checks, glyphs, layers}`: one source file.
    Source(&'a str),
    /// `{target, profile, checks}`: one compiled font file, repaired by the table commands.
    File(&'a str),
    /// `{target: [paths], profile, checks}`: a result about several compiled font files.
    Family(&'a [Value]),
    /// A run on files, whose fonts are listed as `target.fonts` lists them: each result names the
    /// file its font came from ([`file_of`]).
    Files(&'a [Value]),
}

/// How a result of a run on the files of `fonts` names itself: by its font's file; an instance
/// compiled in memory by the run's one source; a result about several fonts by their files.
fn file_of<'a>(hit: &Hit, fonts: &'a [Value]) -> FixParams<'a> {
    let is_source = |f: &Value| f.get("format").and_then(Value::as_str) == Some("source");
    let path = |f: &'a Value| f.get("path").and_then(Value::as_str);
    if let Some(font) = fonts.get(hit.font)
        && let Some(path) = path(font)
    {
        return if is_source(font) { FixParams::Source(path) } else { FixParams::File(path) };
    }
    let mut sources = fonts.iter().filter(|f| is_source(f));
    match (sources.next(), sources.next()) {
        (Some(one), None) if fonts.iter().all(|f| is_source(f) || path(f).is_none()) => path(one).map_or(FixParams::Family(&[]), FixParams::Source),
        (None, None) => FixParams::Family(fonts),
        _ => FixParams::Family(&[]),
    }
}

/// The files `fonts` came from, each once: a collection lists its file for every face.
fn font_files(fonts: &[Value]) -> Vec<&str> {
    let mut seen = HashSet::new();
    fonts.iter().filter_map(|f| f.get("path").and_then(Value::as_str)).filter(|path| seen.insert(*path)).collect()
}

/// The fix of result `id`, with the `audit.fix` call that makes it. A call that selects by check
/// names the `profile` of the run: another one may not hold the check.
fn fix_json(f: &Finding, id: &str, how: FixParams, profile: &str) -> Value {
    let Some(fx) = f.fix else { return json!({"available": false}) };
    let mut m = Map::new();
    let via = match how {
        FixParams::File(_) => super::audit_fix_binary::file_fix_command(fx.id),
        FixParams::Family([]) => None,
        FixParams::Family(_) if fx.id == SYNC_FAMILY_VALUES => Some("tables.recalculate"),
        FixParams::Family(_) => super::audit_fix_binary::file_fix_command(fx.id),
        _ => fix_via(&fx),
    };
    m.insert("available".into(), json!(via.is_some()));
    m.insert("id".into(), json!(fx.id));
    m.insert("safe".into(), json!(fx.safe));
    m.insert("description".into(), json!(fx.description));
    match via {
        Some(via) => {
            let params = match how {
                FixParams::ById => json!({"results": [id]}),
                FixParams::File(path) => json!({"target": path, "profile": profile, "checks": [f.check]}),
                FixParams::Family(fonts) | FixParams::Files(fonts) => json!({"target": font_files(fonts), "profile": profile, "checks": [f.check]}),
                FixParams::BySelection | FixParams::Source(_) => {
                    let mut params = json!({"profile": profile, "checks": [f.check]});
                    if let Some(o) = params.as_object_mut() {
                        if !f.location.glyph.is_empty() {
                            o.insert("glyphs".into(), json!([f.location.glyph]));
                        }
                        // A result of a compiled font or on a whole glyph names no layer.
                        if !f.location.layer.is_empty() {
                            o.insert("layers".into(), json!([f.location.layer]));
                        }
                        if let FixParams::Source(path) = how {
                            o.insert("target".into(), json!(path));
                        }
                    }
                    params
                }
            };
            m.insert("command".into(), json!("audit.fix"));
            m.insert("params".into(), params);
            m.insert("via".into(), json!(via));
        }
        None if matches!(how, FixParams::File(_) | FixParams::Family(_)) => {
            m.insert("reason".into(), json!(NO_FILE_FIX_CALL));
        }
        None => {
            m.insert("reason".into(), json!(NO_FIX_CALL));
        }
    }
    let alternatives: Vec<Value> = glyphcraft_audit::more_fixes(f.check).map(|alt| alternative_json(f, alt, how, profile)).collect();
    if !alternatives.is_empty() {
        m.insert("alternatives".into(), json!(alternatives));
    }
    Value::Object(m)
}

/// A fix the result's check offers after its first. Only `audit.fix` on a compiled font file
/// chooses among them (its `fixes` parameter).
fn alternative_json(f: &Finding, alt: &FixSpec, how: FixParams, profile: &str) -> Value {
    let mut m = Map::new();
    let via = match how {
        FixParams::File(_) => super::audit_fix_binary::file_fix_command(alt.id),
        _ => None,
    };
    m.insert("available".into(), json!(via.is_some()));
    m.insert("id".into(), json!(alt.id));
    m.insert("safe".into(), json!(alt.safe));
    m.insert("description".into(), json!(alt.description));
    match (via, how) {
        (Some(via), FixParams::File(path)) => {
            m.insert("command".into(), json!("audit.fix"));
            m.insert("params".into(), json!({"target": path, "profile": profile, "checks": [f.check], "fixes": [alt.id]}));
            m.insert("via".into(), json!(via));
        }
        _ => {
            m.insert("reason".into(), json!("this fix is chosen with audit.fix fixes on a compiled font file"));
        }
    }
    Value::Object(m)
}

fn result_json(hit: &Hit, id: &str, ids: &[String], how: FixParams, profile: &str) -> Result<Value> {
    let f = &hit.finding;
    let how = match how {
        FixParams::Files(fonts) => file_of(hit, fonts),
        how => how,
    };
    let mut location = serde_json::to_value(&f.location).map_err(|e| EngineError::Internal(e.to_string()))?;
    if let Some(o) = location.as_object_mut()
        && let Some(font) = ids.get(hit.font)
    {
        o.insert("font".into(), json!(font));
        if !hit.master.is_empty() {
            o.insert("master".into(), json!(hit.master));
        }
    }
    let data = serde_json::to_value(&f.data).map_err(|e| EngineError::Internal(e.to_string()))?;
    let mut out = json!({
        "id": id,
        "check": f.check,
        "code": f.code,
        "severity": f.severity.as_str(),
        "message": f.message,
        "location": location,
        "data": data,
        "fix": fix_json(f, id, how, profile),
        "ignored": hit.ignored,
        "stale": false,
    });
    if let (Some(o), Some(why)) = (out.as_object_mut(), &hit.why) {
        say_why(o, why.0.as_deref(), why.1.as_deref());
    }
    Ok(out)
}

/// Writes why and since when a result is ignored, in place of what it said before.
fn say_why(result: &mut Map<String, Value>, reason: Option<&str>, date: Option<&str>) {
    for (key, value) in [("ignoredReason", reason), ("ignoredDate", date)] {
        match value {
            Some(value) => result.insert(key.into(), json!(value)),
            None => result.remove(key),
        };
    }
}

/// Why a check did not run when nothing recorded a reason: the selection left it no layer, glyph or
/// font.
const NOTHING_TO_READ: &str = "the run had nothing for this check to read";
/// Why a check is not in the re-run after `audit.fix`.
const NOT_RUN_AGAIN: &str = "not run again: the call had no fix to make for this check";

/// The id a result gets: its place in the sorted list.
fn result_id(i: usize) -> String {
    format!("r{}", i.saturating_add(1))
}

/// Builds the result document of `docs/spec/21-qa.md` § 4. Ignored results are counted in
/// `summary.ignored`, never in the other counts or a check's status, and listed only with
/// `includeIgnored` (or `all_results`, for the kept run). A check that never ran is `skipped`,
/// with a reason, also when nothing recorded why.
fn document(t: &Target, run: &Run, ex: &Examined, how: FixParams, all_results: bool) -> Result<Value> {
    let ids = t.ids();
    let mut results = Vec::with_capacity(ex.hits.len());
    let mut found = Found::new();
    let mut counts = [0usize; 3];
    let mut ignored = 0usize;
    for (i, hit) in ex.hits.iter().enumerate() {
        if hit.ignored {
            ignored += 1;
            if run.include_ignored || all_results {
                results.push(result_json(hit, &result_id(i), &ids, how, &run.profile)?);
            }
            continue;
        }
        results.push(result_json(hit, &result_id(i), &ids, how, &run.profile)?);
        checks_run::count(&mut found, hit.finding.check, hit.finding.severity);
        if let Some(n) = counts.get_mut(hit.finding.severity as usize) {
            *n += 1;
        }
    }
    let Listed { checks, passed, skipped, errors } = ChecksRun::new(run, ex).list(&found);
    let [fail, warn, info] = counts;
    let mut out = json!({
        "schema": SCHEMA,
        "tool": {"name": "glyphcraft", "version": env!("CARGO_PKG_VERSION")},
        "target": {"kind": t.kind, "path": t.path, "fonts": t.fonts},
        "profile": run.profile,
        "config": run.config_json,
        "summary": {"fail": fail, "warn": warn, "info": info, "passed": passed, "skipped": skipped, "ignored": ignored, "errors": errors, "truncated": ex.tally.truncated},
        "checks": checks,
        "results": results,
    });
    if let Some(o) = out.as_object_mut() {
        if let Some(d) = &t.document {
            o.insert("document".into(), d.clone());
        }
        let warnings: Vec<&String> = run.warnings.iter().chain(&t.notes).collect();
        if !warnings.is_empty() {
            o.insert("warnings".into(), json!(warnings));
        }
    }
    Ok(out)
}

// ── The kept run ────────────────────────────────────────────────────────────────────────────────
//
// The last run of a document lives on its `DocState` until the next run or until the document
// closes; saving keeps it.

/// Where a kept result points.
#[derive(Clone, Debug)]
pub struct ResultRef {
    id: String,
    check: &'static str,
    glyph: String,
    layer: String,
}

/// The last `audit.run` of a document.
#[derive(Debug)]
pub struct KeptRun {
    /// The font the run examined, to tell which glyphs changed since.
    font: Arc<Font>,
    report: Value,
    checks: ChecksRun,
    refs: Vec<ResultRef>,
    /// The registered checks that ran, those that found nothing included.
    ran: BTreeSet<&'static str>,
    run_id: String,
    /// The layer reports, for the next run (`audit.glyphHashCache`).
    cache: Option<Arc<cache::LayerCache>>,
}

fn kept_run(d: &DocState) -> Option<&KeptRun> {
    d.audit_run()
}

/// What the layer checks reported in the last run on a document, for a run on a later copy of it: only the glyphs that
/// changed are examined again (`audit.glyphHashCache`). A window that checks a font on a thread of its own
/// ([`Session::detached`]) keeps it from one run to the next.
#[derive(Clone)]
pub struct AuditMemory(pub Arc<cache::LayerCache>);

impl AuditMemory {
    /// That of the last run on the active document.
    pub fn of(session: &Session) -> Option<AuditMemory> {
        session.active().and_then(kept_run).and_then(|run| run.cache.clone()).map(AuditMemory)
    }

    /// Has the first run on the active document use it.
    pub fn give(self, session: &mut Session) -> Result<()> {
        session.doc_mut()?.set_ext(self);
        Ok(())
    }
}

/// Has `glyph` changed between the kept font and `now`?
fn glyph_changed(then: &Font, now: &Font, glyph: &str) -> bool {
    match (then.glyph(glyph), now.glyph(glyph)) {
        (Some(a), Some(b)) => !Arc::ptr_eq(a, b) && a.layers != b.layers,
        _ => true,
    }
}

/// The curves counted in the font last checked, by its document.
#[derive(Default)]
struct Surveyed {
    document: u64,
    curves: audit::CurveSurvey,
}

/// The font-wide facts of `font`, the active document's.
fn surveyed(s: &mut Session, font: &Font) -> Result<Facts> {
    let id = s.doc()?.id;
    let known = s.slot_mut::<Surveyed>();
    if known.document != id {
        *known = Surveyed { document: id, ..Surveyed::default() };
    }
    Ok(AuditContext::with_curves(font, &mut known.curves).facts())
}

// ── audit.run, audit.results ────────────────────────────────────────────────────────────────────

pub(super) fn run(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("audit.run", v)?;
    let all = p.bool_or("all", false)?;
    if let Some(paths) = target_paths(&p)? {
        return run_paths(s, &p, &paths, true);
    }
    let doc = s.doc()?;
    let mut t = document_target_of(doc);
    let font = doc.font.clone();
    call_values(&p, &mut t.settings)?;
    let mut run = read_run(&p, s, &font, &mut t.settings)?;
    run.keeps_cache = true;
    if !all {
        run.cache = kept_run(doc).and_then(|k| k.cache.clone()).or_else(|| doc.ext::<AuditMemory>().map(|m| Arc::clone(&m.0)));
    }
    run.surveyed = Some(surveyed(s, &font)?);
    let mut ex = examine_target(&mut t, &run, true);
    work::seal()?;
    keep_run(s, &t, &run, &mut ex, font, next_run_id())
}

/// The result document of an `audit.run` of files with the parameters `v`, which no later call
/// refers to.
pub(super) fn check_files(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("audit.run", v)?;
    let paths = target_paths(&p)?.ok_or_else(|| p.bad("`target` is a path or a list of paths"))?;
    run_paths(s, &p, &paths, false)
}

/// The project values a call gives (`values`), over the ones the first source keeps.
fn call_values(p: &Params, settings: &mut DocumentSettings) -> Result<()> {
    let Some(values) = p.opt_object("values")? else { return Ok(()) };
    for (name, value) in values {
        let def = prof::project_value_def(name).ok_or_else(|| p.bad(format!("there is no project value `{name}`")))?;
        let plist = super::audit_profiles::to_plist(value, 0).map_err(|e| p.bad(format!("`values.{name}`: {e}")))?;
        if let Some(plist) = plist {
            settings.values.insert(name.clone(), def.read(&plist).map_err(|e| p.bad(e))?);
        }
    }
    Ok(())
}

/// `audit.run` on files; with `keep`, the run of a single path is kept for `audit.results`.
fn run_paths(s: &mut Session, p: &Params, paths: &[String], keep: bool) -> Result<Value> {
    let one = paths.first().filter(|_| keep && paths.len() == 1);
    let (mut t, kept) = match one {
        Some(path) => file_runs::FileRun::around(path, || load_paths(paths)).map(|(t, run)| (t, Some(run)))?,
        None => (load_paths(paths)?, None),
    };
    call_values(p, &mut t.settings)?;
    let first = t.srcs.first().map(|s| s.model.clone()).unwrap_or_else(|| Arc::new(Font::new("")));
    let mut run = read_run(p, s, &first, &mut t.settings)?;
    if t.srcs.first().is_some_and(|src| src.source) {
        run.data = file_glyph_data(s, &first, paths, &mut run.warnings);
    }
    let ex = examine_target(&mut t, &run, true);
    if kept.is_some() { work::seal() } else { work::check() }?;
    let how = FixParams::Files(&t.fonts);
    let mut report = document(&t, &run, &ex, how, false)?;
    let id = next_run_id();
    set_run_id(&mut report, &id);
    if let Some(mut kept) = kept {
        let mut all = if run.include_ignored { report.clone() } else { document(&t, &run, &ex, how, true)? };
        set_run_id(&mut all, &id);
        kept.set_report(all, ChecksRun::new(&run, &ex), id);
        file_runs::keep(s, kept);
    }
    Ok(report)
}

/// The fonts an `audit.run` of `target` reads outlines from, in its order: the open document's, or
/// the sources and decoded compiled fonts of the files it names.
pub(super) fn target_models(s: &Session, p: &Params) -> Result<Vec<Arc<Font>>> {
    match target_paths(p)? {
        None => Ok(vec![s.doc()?.font.clone()]),
        Some(paths) => Ok(load_paths(&paths)?.srcs.into_iter().map(|src| src.model).collect()),
    }
}

/// The glyph data of the first source a path target names: the files beside it and the user's.
#[cfg(not(target_arch = "wasm32"))]
fn file_glyph_data(s: &Session, font: &Font, paths: &[String], warnings: &mut Vec<String>) -> Option<Arc<GlyphData>> {
    s.glyph_data_beside(font, std::path::Path::new(paths.first()?), warnings).ok()
}

#[cfg(target_arch = "wasm32")]
fn file_glyph_data(_: &Session, _: &Font, _: &[String], _: &mut Vec<String>) -> Option<Arc<GlyphData>> {
    None
}

/// Ids of runs: unique for the life of the process, so a result list can tell whether the
/// engine's kept run is still the one it shows.
static RUNS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// A new run id.
pub(super) fn next_run_id() -> String {
    let n = RUNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed).saturating_add(1);
    format!("run{n}")
}

fn set_run_id(report: &mut Value, id: &str) {
    if let Some(o) = report.as_object_mut() {
        o.insert("runId".into(), json!(id));
    }
}

/// The registered checks that ran in the run `d` keeps; none without one.
pub(super) fn kept_run_checks(d: &DocState) -> impl Iterator<Item = &'static str> + '_ {
    kept_run(d).into_iter().flat_map(|k| k.ran.iter().copied())
}

/// The id of the run the open document keeps, if any.
pub(super) fn kept_run_id(d: &DocState) -> Option<&str> {
    kept_run(d).map(|k| k.run_id.as_str())
}

/// Refuses a call whose `runId` names a run other than the one the document keeps.
pub(super) fn check_run_id(p: &Params, d: &DocState) -> Result<()> {
    is_kept_run(p, kept_run_id(d), "the document", NO_RUN)
}

/// Refuses a call whose `runId` names a run other than `kept`, the one `holder` keeps.
fn is_kept_run(p: &Params, kept: Option<&str>, holder: &str, none: &str) -> Result<()> {
    let Some(asked) = p.opt_str("runId")? else { return Ok(()) };
    match kept {
        Some(kept) if kept == asked => Ok(()),
        Some(kept) => Err(p.bad(format!("the results of run `{asked}` are no longer kept: {holder} keeps run `{kept}`; run the audit again"))),
        None => Err(p.bad(format!("the results of run `{asked}` are no longer kept: {none}"))),
    }
}

/// The path `target` names; `None` for the open document.
fn one_path(p: &Params) -> Result<Option<String>> {
    match target_paths(p)? {
        None => Ok(None),
        Some(mut paths) if paths.len() == 1 => Ok(paths.pop()),
        Some(_) => Err(p.bad("`target` is \"document\" or one path: the run of a list of files is not kept")),
    }
}

/// `audit.clearCache` on a file target: whether a run of it was kept.
pub(super) fn clear_file_run(s: &mut Session, path: &str) -> bool {
    file_runs::clear(s, path)
}

/// Keeps the run `ex` of the open document (which examined `font`) for `audit.results` and
/// `audit.fix` under `run_id`, and returns its result document.
fn keep_run(s: &mut Session, t: &Target, run: &Run, ex: &mut Examined, font: Arc<Font>, run_id: String) -> Result<Value> {
    let mut kept = document(t, run, ex, FixParams::ById, true)?;
    set_run_id(&mut kept, &run_id);
    let report = if run.include_ignored {
        kept.clone()
    } else {
        let mut r = document(t, run, ex, FixParams::ById, false)?;
        set_run_id(&mut r, &run_id);
        r
    };
    let refs = ex
        .hits
        .iter()
        .enumerate()
        .map(|(i, h)| ResultRef {
            id: result_id(i),
            check: h.finding.check,
            glyph: h.finding.location.glyph.clone(),
            layer: h.finding.location.layer.clone(),
        })
        .collect();
    let ran = ex.tally.ran.keys().copied().collect();
    let checks = ChecksRun::new(run, ex);
    let cache = Some(Arc::new(std::mem::take(&mut ex.cache)));
    s.doc_mut()?.keep_audit_run(KeptRun { font, report: kept, checks, refs, ran, run_id, cache });
    Ok(report)
}

/// The text of `v` at `pointer`, empty without one.
fn text_at<'v>(v: &'v Value, pointer: &str) -> &'v str {
    v.pointer(pointer).and_then(Value::as_str).unwrap_or("")
}

/// The kept run `audit.results` reads.
#[derive(Clone, Copy)]
enum KeptResults<'s> {
    Document(&'s DocState, &'s KeptRun),
    File(&'s file_runs::FileRun),
}

fn results(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("audit.results", v)?;
    let path = one_path(&p)?;
    let include = patterns(&p, "checks")?;
    let exclude = patterns(&p, "exclude")?;
    let glyphs: Option<HashSet<&str>> = match p.opt_array("glyphs")? {
        Some(a) if a.len() > glyphcraft_model::MAX_GLYPHS => {
            return Err(p.bad(format!("`glyphs` holds {} names; at most {} are allowed", a.len(), glyphcraft_model::MAX_GLYPHS)));
        }
        _ => p.opt_strings("glyphs")?.map(|v| v.into_iter().collect()),
    };
    let min = severity_param(&p)?;
    let fixable = match p.get("fixable") {
        None => None,
        Some(_) => Some(p.bool_or("fixable", false)?),
    };
    let include_ignored = p.bool_or("includeIgnored", false)?;
    let kept = match &path {
        Some(path) => {
            let none = file_runs::no_run(path);
            is_kept_run(&p, file_runs::run_id(s, path), path, &none)?;
            KeptResults::File(file_runs::find(s, path).ok_or_else(|| p.bad(none))?)
        }
        None => {
            let doc = s.doc()?;
            check_run_id(&p, doc)?;
            KeptResults::Document(doc, kept_run(doc).ok_or_else(|| p.bad(NO_RUN))?)
        }
    };
    // The document's ignore list as it is now: entries added or removed since the run apply.
    let settings = match kept {
        KeptResults::Document(doc, _) => DocumentSettings::read(&doc.font).0,
        KeptResults::File(_) => DocumentSettings::default(),
    };
    let ignore = settings.ignore_index();
    let mut ignored_count = 0usize;
    let (made, checks) = match kept {
        KeptResults::Document(_, last) => (&last.report, &last.checks),
        KeptResults::File(last) => (&last.report, &last.checks),
    };
    let list = made.get("results").and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
    let place = |r: &Value| (text_at(r, "/check").to_string(), text_at(r, "/location/glyph").to_string());
    let severity_of = |r: &Value| Severity::parse(text_at(r, "/severity")).unwrap_or(Severity::Info);
    // Whether a result is on the list, and the entry of the document's own list.
    let on_list = |r: &Value| match kept {
        KeptResults::Document(..) => {
            let (check, glyph) = (text_at(r, "/check"), text_at(r, "/location/glyph"));
            let master = r.pointer("/location/master").and_then(Value::as_str);
            let location = r.get("location").and_then(Value::as_object).map(super::audit_profiles::result_location).unwrap_or_default();
            let entry = ignore.entry(check, (!glyph.is_empty()).then_some(glyph), master, &location);
            (entry.is_some(), entry)
        }
        KeptResults::File(_) => (r.get("ignored").and_then(Value::as_bool).unwrap_or(false), None),
    };
    // A check stands as its results do, also those the call does not ask for.
    let mut found = Found::new();
    let mut ignored_of = Vec::with_capacity(list.len());
    for r in list {
        let ignored = on_list(r);
        if !ignored.0 {
            checks_run::count(&mut found, text_at(r, "/check"), severity_of(r));
        }
        ignored_of.push(ignored);
    }
    let Listed { checks, passed, skipped, .. } = checks.list(&found);
    let mut report = made.clone();
    let file_stale = matches!(kept, KeptResults::File(last) if last.stale());
    let mut changed: HashMap<String, bool> = HashMap::new();
    let mut listed = Vec::new();
    let (mut counts, mut stale_count) = ([0usize; 3], 0usize);
    for (mut r, (ignored, entry)) in list.iter().cloned().zip(ignored_of) {
        let (check, glyph) = place(&r);
        let (check, severity) = (check.as_str(), severity_of(&r));
        let available = r.pointer("/fix/available").and_then(Value::as_bool).unwrap_or(false);
        let wanted = (include.is_empty() || include.iter().any(|pat| audit::matches_pattern(check, pat)))
            && !exclude.iter().any(|pat| audit::matches_pattern(check, pat))
            && glyphs.as_ref().is_none_or(|set| set.contains(glyph.as_str()))
            && severity <= min
            && fixable.is_none_or(|f| f == available);
        if !wanted {
            continue;
        }
        if let Some(o) = r.as_object_mut() {
            o.insert("ignored".into(), json!(ignored));
            if matches!(kept, KeptResults::Document(..)) {
                say_why(o, entry.and_then(|e| e.reason.as_deref()), entry.and_then(|e| e.date.as_deref()));
            }
        }
        if ignored {
            ignored_count += 1;
            if !include_ignored {
                continue;
            }
        }
        let stale = match kept {
            KeptResults::Document(doc, last) => {
                !glyph.is_empty() && *changed.entry(glyph.clone()).or_insert_with(|| glyph_changed(&last.font, &doc.font, &glyph))
            }
            KeptResults::File(_) => file_stale,
        };
        if let Some(o) = r.as_object_mut() {
            o.insert("stale".into(), json!(stale));
        }
        stale_count += usize::from(stale);
        if !ignored && let Some(n) = counts.get_mut(severity as usize) {
            *n += 1;
        }
        listed.push(r);
    }
    if let Some(o) = report.as_object_mut() {
        o.insert("results".into(), Value::Array(listed));
        o.insert("checks".into(), Value::Array(checks));
        if let Some(Value::Object(summary)) = o.get_mut("summary") {
            let [fail, warn, info] = counts;
            summary.insert("fail".into(), json!(fail));
            summary.insert("warn".into(), json!(warn));
            summary.insert("info".into(), json!(info));
            summary.insert("passed".into(), json!(passed));
            summary.insert("skipped".into(), json!(skipped));
            summary.insert("stale".into(), json!(stale_count));
            summary.insert("ignored".into(), json!(ignored_count));
        }
    }
    Ok(report)
}

// ── audit.fix ───────────────────────────────────────────────────────────────────────────────────

/// One layer to repair and the checks whose findings select it.
struct Group {
    glyph: String,
    layer: String,
    master: String,
    checks: BTreeSet<&'static str>,
    /// The findings of the selected binary and family checks about this layer's glyph, which
    /// `audit.fix` cannot check again layer by layer.
    outside: Vec<Finding>,
    /// The checks with a result on this layer that is on the ignore list.
    ignored: BTreeSet<&'static str>,
}

/// The groups of a call, by glyph and layer index.
type Groups = BTreeMap<(usize, usize), Group>;

fn group_at<'g>(groups: &'g mut Groups, gi: usize, li: usize, glyph: &str, layer: &Layer) -> &'g mut Group {
    groups.entry((gi, li)).or_insert_with(|| Group {
        glyph: glyph.to_string(),
        layer: layer.id.clone(),
        master: layer.master.clone(),
        checks: BTreeSet::new(),
        outside: Vec::new(),
        ignored: BTreeSet::new(),
    })
}

/// Does `c` read more than one layer, with a fix that is a layer step `audit.fix` can make?
fn outside_step(c: &CheckSpec) -> bool {
    c.scope != CheckScope::Layer && c.fix.is_some_and(|f| FIX_ORDER.contains(&f.id) && fix_via(&f).is_some())
}

/// Whether a finding about the layer `named` is fixed on `layer`: on the one it names, else on every master layer of its
/// glyph. [`MATCH`] takes all layers that interpolate: two that agree would not any more with one of them matched.
fn fixed_on(fix: Option<FixSpec>, named: &str, layer: &Layer) -> bool {
    let together = fix.is_some_and(|f| f.id == MATCH) && (layer.is_master_layer() || !layer.info.attrs.coordinates.is_empty());
    together || if named.is_empty() { layer.is_master_layer() } else { layer.id == named }
}

/// Adds the findings of glyph, binary and family checks to the layers they are fixed on
/// ([`fixed_on`]; a glyph of a compiled font is named after its source glyph). With `create` false only layers already in `groups` that
/// selected the finding's check take it.
fn add_outside(font: &Font, findings: Vec<Finding>, run: &Run, create: bool, groups: &mut Groups) {
    let index: HashMap<&str, usize> = font.glyphs.as_arcs().iter().enumerate().map(|(i, g)| (g.name.as_str(), i)).collect();
    for f in findings {
        if f.location.glyph.is_empty() || run.glyphs.as_ref().is_some_and(|set| !set.contains(&f.location.glyph)) {
            continue;
        }
        let Some((gi, g)) = index.get(f.location.glyph.as_str()).and_then(|&i| font.glyphs.as_arcs().get(i).map(|g| (i, g))) else { continue };
        for (li, layer) in g.layers.iter().enumerate() {
            if !fixed_on(f.fix, &f.location.layer, layer) || run.layers.as_ref().is_some_and(|set| !set.contains(&layer.id)) {
                continue;
            }
            if !create && !groups.get(&(gi, li)).is_some_and(|x| x.checks.contains(f.check)) {
                continue;
            }
            let group = group_at(groups, gi, li, &g.name, layer);
            group.checks.insert(f.check);
            group.outside.push(f.clone());
        }
    }
}

/// The findings of `checks` on the open document, compiling it when they read compiled fonts. All
/// of them count, also those of a check over the result cap; results on the ignore list only when
/// the call names its results.
fn outside_findings(doc: &DocState, run: &Run, checks: Vec<&'static CheckSpec>) -> Result<Vec<Finding>> {
    let run = Run { checks, modules: crate::extensions::ModuleChecks::default(), ..run.clone() };
    let ex = examine_target(&mut document_target_of(doc), &run, false);
    work::check()?;
    Ok(ex.hits.into_iter().filter(|h| run.by_id || !h.ignored).map(|h| h.finding).collect())
}

/// The Font Info fixes a call selected, by fix id, with the checks that asked for each.
type InfoFixes = BTreeMap<&'static str, Vec<&'static CheckSpec>>;

/// Is `fix` one of the Font Info fixes of the first stage?
fn is_info_fix(fix: &str) -> bool {
    super::audit_fix_info::source_command(fix).is_some()
}

/// The command `audit.fix` runs for `fx` on the open document: the Font Info command of a fix
/// of the first stage, or the check's command for a layer step `audit.fix` builds calls for.
/// `None` when the call cannot be made yet.
fn fix_via(fx: &FixSpec) -> Option<&'static str> {
    let command = match super::audit_fix_info::source_command(fx.id) {
        Some(command) => command,
        None if font_steps::is_font_step(fx.id) => return font_steps::command(fx.id),
        None if FIX_ORDER.contains(&fx.id) => fx.command?,
        None => return None,
    };
    super::registry::find(command).is_some().then_some(command)
}

/// What `audit.fix` reports.
#[derive(Default)]
struct FixReport {
    applied: Vec<Value>,
    backups: Vec<Value>,
    skipped: Vec<Value>,
    planned: Vec<Value>,
    /// The checks that find more on a glyph after its repairs.
    raised: Vec<Value>,
    /// The glyph and layer of each composite `realignComponents` aligned.
    realigned: Vec<(String, String)>,
}

/// Marks a document of `audit.fix` on a file whose components stay where the file states them: automatic alignment is
/// off in its font, and as the file has it (the value here) only while the checks select what to fix and the steps of
/// [`READS_ALIGNMENT`] run.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub(super) struct StatedPositions(pub(super) Option<bool>);

/// Gives the font of a document marked [`StatedPositions`] the file's own alignment setting (`own`), or turns alignment
/// off. Other documents stay as they are.
fn alignment_of_file(s: &mut Session, own: bool) -> Result<()> {
    let doc = s.doc_mut()?;
    let Some(&StatedPositions(stated)) = doc.ext::<StatedPositions>() else { return Ok(()) };
    let want = if own { stated } else { Some(true) };
    if doc.font.info.settings.disables_automatic_alignment != want {
        let font = Arc::make_mut(&mut doc.font);
        Arc::make_mut(&mut font.info).settings.disables_automatic_alignment = want;
    }
    Ok(())
}

/// Aligns the composites `realignComponents` aligned once more, in a document marked [`StatedPositions`]: a later fix may
/// have changed a glyph they use, and nothing else moves them there.
fn follow_realigned(s: &mut Session, realigned: &[(String, String)]) -> Result<()> {
    if realigned.is_empty() || s.doc()?.ext::<StatedPositions>().is_none() {
        return Ok(());
    }
    alignment_of_file(s, true)?;
    let data = s.glyph_data()?;
    // A composite of composites settles one level a pass.
    for _ in 0..MAX_DECOMPOSE_LEVELS {
        work::check()?;
        let font = s.font()?;
        // One that cannot be aligned any more stays where its own step put it.
        let moved: Vec<(&(String, String), Layer)> =
            realigned.iter().filter_map(|at| Some((at, glyphcraft_components::align::align_layer(font, &data, &at.0, &at.1).ok()??))).collect();
        if moved.is_empty() {
            break;
        }
        s.edit(FIX_LABEL, |font| {
            for ((glyph, layer), aligned) in moved {
                let mut edited = font.glyph_mut(glyph)?;
                if let Some(place) = edited.layers.iter_mut().find(|l| l.id == *layer) {
                    *place = aligned;
                }
            }
            Ok(())
        })?;
    }
    alignment_of_file(s, false)
}

impl FixReport {
    fn skip(&mut self, glyph: Option<&str>, layer: Option<&str>, check: Option<&str>, fix: Option<&str>, reason: impl Into<String>) {
        let mut m = Map::new();
        for (key, value) in [("glyph", glyph), ("layer", layer), ("check", check), ("fix", fix)] {
            if let Some(value) = value {
                m.insert(key.into(), json!(value));
            }
        }
        m.insert("reason".into(), json!(reason.into()));
        self.skipped.push(Value::Object(m));
    }

    /// As [`FixReport::skip`], for what stays because of `held`: `locked`, or `components` that only `safeOnly: false` takes
    /// apart.
    fn hold(&mut self, held: &str, glyph: &str, layer: Option<&str>, check: Option<&str>, fix: Option<&str>, reason: impl Into<String>) {
        self.skip(Some(glyph), layer, check, fix, reason);
        if let Some(Value::Object(entry)) = self.skipped.last_mut() {
            entry.insert("held".into(), json!(held));
        }
    }

    /// Lists a fix that was made and undone.
    fn take_back(&mut self, glyph: &str, check: &str, fix: &str, harm: Harm) {
        self.skip(Some(glyph), None, Some(check), Some(fix), harm.reason());
        if let Some(Value::Object(entry)) = self.skipped.last_mut() {
            entry.insert("takenBack".into(), json!(harm.id()));
        }
    }

    /// Lists what the checks find on `glyph` after its repairs and did not before, but for the checks somebody ignores there.
    fn raise(&mut self, glyph: &str, before: &Faults, after: &Faults, settings: &DocumentSettings) {
        for Raised { check, before, after } in before.raised(after) {
            if settings.is_ignored(check, Some(glyph), None, &prof::Location::default()) {
                continue;
            }
            let label = audit::find(check).map_or(check, |spec| spec.label);
            self.raised.push(json!({"glyph": glyph, "check": check, "label": label, "before": before, "after": after}));
        }
    }
}

/// The selection keys `results` cannot be combined with.
const FILTER_KEYS: [&str; 7] = ["profile", "checks", "exclude", "groups", "glyphs", "masters", "layers"];

fn fix(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("audit.fix", v)?;
    if super::audit_fix_binary::is_file_target(&p) {
        if p.get("runId").is_some()
            && let Some(path) = one_path(&p)?
        {
            is_kept_run(&p, file_runs::run_id(s, &path), &path, &file_runs::no_run(&path))?;
        }
        return super::audit_fix_binary::fix_file(s, v);
    }
    check_run_id(&p, s.doc()?)?;
    if let Some(key) = ["output", "outputDir"].iter().find(|k| p.get(k).is_some()) {
        return Err(EngineError::Unsupported(format!("writing a fixed copy to `{key}`; fix the open document and save it")));
    }
    if p.get("fixes").is_some() {
        return Err(p.bad("`fixes` chooses among the fixes of a compiled font file; on the open document, select results with `results` or `checks`"));
    }
    let safe_only = p.bool_or("safeOnly", true)?;
    let dry = p.bool_or("dryRun", false)?;
    let backup = match p.opt_str("keepOriginal")? {
        None | Some("backupLayer") => true,
        Some("none") => false,
        Some(_) => return Err(p.bad("`keepOriginal` must be \"backupLayer\" or \"none\"")),
    };
    alignment_of_file(s, true)?;
    let mut report = FixReport::default();
    let mut info = InfoFixes::new();
    let mut steps = font_steps::Selected::default();
    let (mut run, groups) = match p.opt_array("results")? {
        Some(ids) => {
            if let Some(key) = FILTER_KEYS.iter().find(|k| p.get(k).is_some()) {
                return Err(p.bad(format!("give `results` or the filters (`{key}`…), not both")));
            }
            if ids.len() > MAX_RESULT_IDS {
                return Err(p.bad(format!("`results` holds {} ids; at most {MAX_RESULT_IDS} are allowed", ids.len())));
            }
            let ids = p.strings("results")?;
            let font = s.font()?;
            let mut settings = DocumentSettings::read(font).0;
            let mut run = Run { by_id: true, ..read_run(&p, s, font, &mut settings)? };
            let groups = groups_from_ids(s, &p, &ids, &mut run, &mut info, &mut steps, &mut report)?;
            (run, groups)
        }
        None => {
            let doc = s.doc()?;
            let mut settings = DocumentSettings::read(&doc.font).0;
            let run = read_run(&p, s, &doc.font, &mut settings)?;
            // Every finding counts here: a check over the result cap is still fixed.
            let ex = examine(&doc.font, &run, false);
            work::check()?;
            let mut groups = groups_from_hits(&doc.font, &ex.hits);
            let outside: Vec<&'static CheckSpec> = run.checks.iter().copied().filter(|c| outside_step(c)).collect();
            if !outside.is_empty() {
                add_outside(&doc.font, outside_findings(doc, &run, outside)?, &run, true, &mut groups);
            }
            // The Font Info fixes answer findings of every scope, so those checks run in full,
            // compiling the source when they read compiled fonts.
            // So do the font-wide steps; each of them runs its checks again before it acts.
            let whole: Vec<&'static CheckSpec> =
                run.checks.iter().copied().filter(|c| c.fix.is_some_and(|f| is_info_fix(f.id) || font_steps::is_font_step(f.id))).collect();
            if !whole.is_empty() {
                let whole_run = Run { checks: whole, modules: crate::extensions::ModuleChecks::default(), ..run.clone() };
                let ex = examine_target(&mut document_target_of(doc), &whole_run, false);
                work::check()?;
                for h in ex.hits.iter().filter(|h| !h.ignored) {
                    if let (Some(fx), Some(spec)) = (h.finding.fix, audit::find(h.finding.check)) {
                        if is_info_fix(fx.id) {
                            add_info(&mut info, fx.id, spec);
                        } else {
                            add_info(&mut steps.fixes, fx.id, spec);
                        }
                    }
                }
            }
            steps.limit(run.glyphs.as_ref());
            (run, groups.into_values().collect::<Vec<Group>>())
        }
    };
    let touched: HashSet<String> = groups.iter().map(|g| g.glyph.clone()).collect();
    let facts = { AuditContext::new(s.font()?).facts() };
    let how = How { safe_only, dry, backup, facts };
    alignment_of_file(s, false)?;
    s.one_step(FIX_LABEL, |s| {
        fix_info(s, &info, &how, &mut report)?;
        font_steps::run_steps(s, &run, &steps, &font_steps::DATA_STEPS, &how, &mut report)?;
        let guard = Guard::new(s.font()?, &run, facts, safe_only);
        for layers in groups.chunk_by(|a, b| a.glyph == b.glyph) {
            fix_glyph(s, &run, layers, &how, &guard, &mut report)?;
        }
        follow_realigned(s, &report.realigned)?;
        font_steps::run_steps(s, &run, &steps, &font_steps::LATE_STEPS, &how, &mut report)?;
        Ok(())
    })?;
    // A step that runs again says the same again.
    let mut told = HashSet::new();
    report.skipped.retain(|entry| told.insert(entry.to_string()));
    // `remaining`: the same checks on the glyphs involved, as they are now, and the checks of
    // the Font Info fixes on the whole font; the font-wide steps' checks on the glyphs they
    // were given.
    run.glyphs = match (steps.fixes.is_empty(), steps.named()) {
        (true, _) => Some(touched),
        (false, None) => None,
        (false, Some(named)) => Some(named.into_iter().chain(touched).collect()),
    };
    let doc = s.doc()?;
    let mut target = document_target_of(doc);
    let used_outside: Vec<&'static CheckSpec> =
        run.checks.iter().copied().filter(|c| c.scope != CheckScope::Layer && groups.iter().any(|g| g.checks.contains(c.id))).collect();
    let selected = run.checks.clone();
    let mut ex = if info.is_empty() && used_outside.is_empty() && steps.fixes.is_empty() {
        examine(&doc.font, &run, true)
    } else {
        let mut checks: Vec<&'static CheckSpec> = run.checks.iter().copied().filter(|c| c.scope == CheckScope::Layer).collect();
        for &spec in info.values().flatten().chain(&used_outside).chain(steps.fixes.values().flatten()) {
            if !checks.iter().any(|c| c.id == spec.id) {
                checks.push(spec);
            }
        }
        run.checks = CHECKS.iter().filter(|c| checks.iter().any(|k| k.id == c.id)).collect();
        examine_target(&mut target, &run, true)
    };
    work::check()?;
    // The document lists every selected check; one left out of the re-run did not pass.
    run.checks = CHECKS.iter().filter(|c| run.checks.iter().chain(&selected).any(|k| k.id == c.id)).collect();
    for c in &run.checks {
        if !ex.tally.ran.contains_key(c.id) && !ex.tally.skipped.contains_key(c.id) {
            ex.tally.skip(c.id, NOT_RUN_AGAIN);
        }
    }
    let remaining = document(&target, &run, &ex, FixParams::BySelection, false)?;
    let mut out = json!({
        "applied": report.applied,
        "backups": report.backups,
        "skipped": report.skipped,
        "raised": report.raised,
        "remaining": remaining,
        "dryRun": dry,
    });
    if dry && let Some(o) = out.as_object_mut() {
        o.insert("planned".into(), Value::Array(report.planned));
    }
    Ok(out)
}

/// The layers and checks named by result ids of the kept run.
fn groups_from_ids(
    s: &Session,
    p: &Params,
    ids: &[&str],
    run: &mut Run,
    info: &mut InfoFixes,
    steps: &mut font_steps::Selected,
    report: &mut FixReport,
) -> Result<Vec<Group>> {
    let doc = s.doc()?;
    let last = kept_run(doc).ok_or_else(|| p.bad(NO_RUN))?;
    let (then, refs) = (last.font.clone(), last.refs.clone());
    let index: HashMap<&str, &ResultRef> = refs.iter().map(|r| (r.id.as_str(), r)).collect();
    let at: HashMap<&str, usize> = doc.font.glyphs.as_arcs().iter().enumerate().map(|(i, g)| (g.name.as_str(), i)).collect();
    let mut groups = Groups::new();
    let mut checks: Vec<&'static CheckSpec> = Vec::new();
    for id in ids {
        let r = index.get(id).ok_or_else(|| p.bad(format!("`results`: the last audit has no result `{id}`")))?;
        if let Some(spec) = audit::find(r.check)
            && let Some(fx) = spec.fix
            && is_info_fix(fx.id)
        {
            add_info(info, fx.id, spec);
            continue;
        }
        if let Some(spec) = audit::find(r.check)
            && let Some(fx) = spec.fix
            && font_steps::is_font_step(fx.id)
        {
            add_info(&mut steps.fixes, fx.id, spec);
            steps.name(fx.id, &r.glyph);
            continue;
        }
        if r.glyph.is_empty() {
            report.skip(None, None, Some(r.check), None, format!("{id} sums up many results and names no layer: fix by check instead"));
            continue;
        }
        if glyph_changed(&then, &doc.font, &r.glyph) {
            report.skip(
                Some(&r.glyph),
                Some(&r.layer),
                Some(r.check),
                None,
                format!("{id}: the glyph changed since the audit ran; run audit.run again"),
            );
            continue;
        }
        let Some((gi, g)) = at.get(r.glyph.as_str()).and_then(|&i| doc.font.glyphs.as_arcs().get(i).map(|g| (i, g))) else {
            report.skip(Some(&r.glyph), Some(&r.layer), Some(r.check), None, format!("{id}: the glyph no longer exists"));
            continue;
        };
        // A result of a compiled font names no layer: it is fixed on every master layer.
        let fix = audit::find(r.check).and_then(|spec| spec.fix);
        let places: Vec<(usize, &Layer)> = g.layers.iter().enumerate().filter(|(_, l)| fixed_on(fix, &r.layer, l)).collect();
        if places.is_empty() || (!r.layer.is_empty() && !places.iter().any(|(_, l)| l.id == r.layer)) {
            report.skip(Some(&r.glyph), Some(&r.layer), Some(r.check), None, format!("{id}: the layer no longer exists"));
            continue;
        }
        let Some(spec) = audit::find(r.check) else { continue };
        if !checks.iter().any(|c| c.id == spec.id) {
            checks.push(spec);
        }
        for (li, layer) in places {
            group_at(&mut groups, gi, li, &g.name, layer).checks.insert(spec.id);
        }
    }
    run.checks = CHECKS.iter().filter(|c| checks.iter().any(|k| k.id == c.id)).collect();
    run.glyphs = Some(groups.values().map(|g| g.glyph.clone()).collect());
    run.layers = Some(groups.values().map(|g| g.layer.clone()).collect());
    let outside: Vec<&'static CheckSpec> = run.checks.iter().copied().filter(|c| outside_step(c)).collect();
    if !outside.is_empty() {
        add_outside(&doc.font, outside_findings(doc, run, outside)?, run, false, &mut groups);
    }
    Ok(groups.into_values().collect())
}

/// The layers with findings that have a fix, in font order, each with the checks that reported
/// it. Findings without a fix stay in `remaining` and are not listed as skipped; results on the
/// ignore list are left alone.
fn groups_from_hits(font: &Font, hits: &[Hit]) -> Groups {
    let mut groups = Groups::new();
    for h in hits.iter().filter(|h| {
        !h.ignored && !h.finding.location.glyph.is_empty() && h.finding.fix.is_some_and(|f| !is_info_fix(f.id) && !font_steps::is_font_step(f.id))
    }) {
        if font.glyph(&h.finding.location.glyph).is_none() {
            continue;
        }
        groups
            .entry((h.glyph, h.layer))
            .or_insert_with(|| Group {
                glyph: h.finding.location.glyph.clone(),
                layer: h.finding.location.layer.clone(),
                master: h.master.clone(),
                checks: BTreeSet::new(),
                outside: Vec::new(),
                ignored: BTreeSet::new(),
            })
            .checks
            .insert(h.finding.check);
    }
    for h in hits.iter().filter(|h| h.ignored) {
        if let Some(group) = groups.get_mut(&(h.glyph, h.layer)) {
            group.ignored.insert(h.finding.check);
        }
    }
    groups
}

fn add_info(info: &mut InfoFixes, fix: &'static str, spec: &'static CheckSpec) {
    let checks = info.entry(fix).or_default();
    if !checks.iter().any(|c| c.id == spec.id) {
        checks.push(spec);
    }
}

/// The first stage: each selected Font Info fix runs once, in the order of § 5, through its
/// command with that command's defaults. With `dryRun` the command runs as a dry run too and its
/// planned edits are listed. Each command is one edit, so one that fails changes nothing and is
/// listed in `skipped`.
fn fix_info(s: &mut Session, info: &InfoFixes, how: &How, report: &mut FixReport) -> Result<()> {
    for (fix, command) in super::audit_fix_info::SOURCE_FIXES {
        let Some(checks) = info.get(fix) else { continue };
        let mut allowed = Vec::new();
        for c in checks {
            if how.safe_only && !c.fix.is_some_and(|f| f.safe) {
                report.skip(None, None, Some(c.id), Some(fix), "the fix changes the design: give safeOnly: false");
            } else {
                allowed.push(c.id);
            }
        }
        if allowed.is_empty() {
            continue;
        }
        if super::registry::find(command).is_none() {
            report.skip(None, None, None, Some(fix), NO_FIX_CALL);
            continue;
        }
        let params = json!({});
        let call = if how.dry { json!({"dryRun": true}) } else { params.clone() };
        match s.execute(command, &call) {
            Ok(r) => {
                let changed = r.get("changed").cloned().unwrap_or_else(|| json!([]));
                if how.dry {
                    report.planned.push(json!({"fix": fix, "command": command, "params": params, "checks": allowed, "changed": changed}));
                } else if changed.as_array().is_some_and(|a| !a.is_empty()) {
                    report.applied.push(json!({"fix": fix, "command": command, "params": params, "checks": allowed, "changed": changed}));
                }
            }
            Err(EngineError::Cancelled) => return Err(EngineError::Cancelled),
            Err(e) => report.skip(None, None, None, Some(fix), format!("the fix failed and changed nothing: {e}")),
        }
    }
    Ok(())
}

/// The layer `id` of `glyph`.
fn find_layer<'f>(font: &'f Font, glyph: &str, id: &str) -> Option<(&'f Arc<Glyph>, &'f Layer)> {
    let g = font.glyph(glyph)?;
    g.layers.iter().find(|l| l.id == id).map(|l| (g, l))
}

/// The paths a set of findings touches, by shape index.
fn paths_of(layer: &Layer, findings: &[Finding], keep: impl Fn(&Path) -> bool) -> Vec<usize> {
    let mut set = BTreeSet::new();
    for f in findings {
        let l = &f.location;
        set.extend(l.shapes.iter().copied());
        set.extend(l.points.iter().map(|[s, _]| *s));
        set.extend(l.segments.iter().map(|[s, _]| *s));
    }
    set.into_iter().filter(|&i| matches!(layer.shapes.get(i), Some(Shape::Path(p)) if keep(p))).collect()
}

/// Most steps [`with_nested`] takes: box tests, and path elements looked at for each node tested.
const MAX_NESTING_WORK: usize = 50_000_000;
/// Most nodes of a path [`with_nested`] tests.
const MAX_NESTING_NODES: usize = 8;

/// `paths` and the paths Remove Overlap has to merge with them for the glyph to keep its drawing:
/// those inside one of them that run the other way, and so on inwards. Without the counter
/// between them, a stroke inside a counter would melt into the contour around it. A path that
/// crosses itself can run both ways, so the direction around the inner path counts, not that of
/// the whole outer one. Every closed path when finding them takes too long: the union of all of
/// them keeps the drawing too.
fn with_nested(layer: &Layer, paths: Vec<usize>) -> Vec<usize> {
    use glyphcraft_geom::{BezPath, Point, Rect, Shape as _};
    struct Contour {
        index: usize,
        path: BezPath,
        area: f64,
        bounds: Rect,
        nodes: Vec<Point>,
        taken: bool,
    }
    let mut taken: BTreeSet<usize> = paths.into_iter().collect();
    let mut contours: Vec<Contour> = Vec::new();
    for (index, shape) in layer.shapes.iter().enumerate() {
        let Shape::Path(p) = shape else { continue };
        let Some(path) = p.closed.then(|| p.to_bez().ok()).flatten().filter(|b| !b.elements().is_empty()) else { continue };
        let on: Vec<Point> = p.nodes.iter().filter(|n| n.on_curve()).map(|n| Point::new(n.x, n.y)).collect();
        let nodes = on.iter().copied().step_by(on.len().div_ceil(MAX_NESTING_NODES).max(1)).collect();
        contours.push(Contour { index, area: path.area(), bounds: path.bounding_box(), path, nodes, taken: taken.contains(&index) });
    }
    let mut todo: Vec<usize> = contours.iter().enumerate().filter(|(_, c)| c.taken).map(|(i, _)| i).collect();
    let mut work = 0usize;
    while let Some(outer) = todo.pop() {
        let Some(o) = contours.get(outer) else { continue };
        let mut found = Vec::new();
        for (i, c) in contours.iter().enumerate() {
            work = work.saturating_add(1);
            let boxed = o.bounds.x0 <= c.bounds.x0 && o.bounds.y0 <= c.bounds.y0 && o.bounds.x1 >= c.bounds.x1 && o.bounds.y1 >= c.bounds.y1;
            if c.taken || !boxed {
                continue;
            }
            work = work.saturating_add(o.path.elements().len().saturating_mul(c.nodes.len()));
            if work > MAX_NESTING_WORK {
                break;
            }
            if c.nodes.iter().filter(|n| f64::from(o.path.winding(**n)) * c.area < 0.0).count() * 2 > c.nodes.len() {
                found.push(i);
            }
        }
        if work > MAX_NESTING_WORK {
            taken.extend(contours.iter().map(|c| c.index));
            break;
        }
        for i in found {
            if let Some(c) = contours.get_mut(i) {
                c.taken = true;
                taken.insert(c.index);
            }
            todo.push(i);
        }
    }
    taken.into_iter().collect()
}

/// The lowest, then leftmost, on-curve node of a path.
fn lowest_leftmost(path: &Path) -> Option<usize> {
    let mut best: Option<(usize, f64, f64)> = None;
    for (i, n) in path.nodes.iter().enumerate().filter(|(_, n)| n.on_curve()) {
        if best.is_none_or(|(_, x, y)| n.y < y || (n.y == y && n.x < x)) {
            best = Some((i, n.x, n.y));
        }
    }
    best.map(|(i, _, _)| i)
}

/// The command calls that carry out `fix` for these findings on one layer. Contours that cannot
/// be done are listed in `report`.
#[allow(clippy::too_many_arguments)]
fn calls_for(
    fix: &str,
    command: &'static str,
    font: &Font,
    glyph: &Glyph,
    layer: &Layer,
    findings: &[Finding],
    main_curve: Option<CurveType>,
    report: &mut FixReport,
    held: &mut BTreeSet<Held>,
) -> Vec<(&'static str, Value)> {
    let (g, l) = (glyph.name.as_str(), layer.id.as_str());
    let whole = || vec![(command, json!({"glyph": g, "layer": l}))];
    let delete = |shapes: BTreeSet<usize>| {
        let shapes: Vec<usize> = shapes.into_iter().filter(|&i| matches!(layer.shapes.get(i), Some(Shape::Path(_)))).collect();
        if shapes.is_empty() { Vec::new() } else { vec![(command, json!({"glyph": g, "layer": l, "shapes": shapes}))] }
    };
    let points = || {
        let set: BTreeSet<[usize; 2]> = findings.iter().flat_map(|f| f.location.points.iter().copied()).collect();
        set.into_iter().collect::<Vec<_>>()
    };
    let some = |shapes: Vec<usize>, extra: Option<(&str, Value)>| {
        if shapes.is_empty() {
            return Vec::new();
        }
        let mut params = json!({"glyph": g, "layer": l, "shapes": shapes});
        if let (Some((key, value)), Some(o)) = (extra, params.as_object_mut()) {
            o.insert(key.into(), value);
        }
        vec![(command, params)]
    };
    match fix {
        "closePaths" => some(paths_of(layer, findings, |p| !p.closed && p.nodes.iter().filter(|n| n.on_curve()).count() >= 2), None),
        "tidyPaths" => {
            // Curves the almost-straight check reported are straightened as far as it reported.
            let straighten = findings.iter().filter_map(|f| f.data.get("deviation")).fold(0.0, |a: f64, &d| a.max(d));
            some(
                paths_of(layer, findings, |_| true),
                (straighten > 0.0).then(|| ("straighten", json!((straighten + STRAIGHTEN_MARGIN).min(MAX_STRAIGHTEN)))),
            )
        }
        "addExtremes" => {
            // The distance the check was given, where it is not the one Add Extremes goes by itself.
            let least = findings.iter().find_map(|f| f.data.get("minSegment"));
            some(paths_of(layer, findings, |_| true), least.map(|&units| ("minSegment", json!(units))))
        }
        "addInflections" => some(paths_of(layer, findings, |_| true), None),
        "removeOverlap" => {
            let mut calls = some(with_nested(layer, paths_of(layer, findings, |_| true)), Some(("keepOpenPaths", json!(true))));
            for params in calls.iter_mut().filter_map(|(_, params)| params.as_object_mut()) {
                params.insert("ignoreLocks".into(), json!(true));
            }
            calls
        }
        // Only the paths reported: shape order and start nodes stay as the other masters have them.
        "correctPathDirection" => some(paths_of(layer, findings, |p| p.closed), None),
        "roundCoordinates" => whole(),
        // Each finding names the first path and its copy; the copies go.
        "removeDuplicateContours" => delete(findings.iter().flat_map(|f| f.location.shapes.iter().skip(1).copied()).collect()),
        "deleteTinyContours" => delete(findings.iter().flat_map(|f| f.location.shapes.iter().copied()).collect()),
        "convertCurveType" => match main_curve {
            Some(CurveType::Quadratic) => vec![("path.convertToQuadratic", json!({"glyph": g, "layer": l}))],
            Some(CurveType::Cubic) => vec![("path.convertToCubic", json!({"glyph": g, "layer": l}))],
            None => Vec::new(),
        },
        "setSmooth" => {
            let points = points();
            if points.is_empty() {
                Vec::new()
            } else {
                vec![(command, json!({"glyph": g, "layer": l, "points": points, "to": "smooth", "keepOutline": true}))]
            }
        }
        "harmonize" => {
            let points = points();
            if points.is_empty() { Vec::new() } else { vec![(command, json!({"glyph": g, "layer": l, "points": points}))] }
        }
        "setStartPoint" => {
            let masters: Vec<&Layer> = glyph.layers.iter().filter(|x| x.is_master_layer()).collect();
            let mut calls = Vec::new();
            let mut done = BTreeSet::new();
            for f in findings {
                let Some(&[shape, _]) = f.location.points.first() else { continue };
                let Some(Shape::Path(path)) = layer.shapes.get(shape) else { continue };
                let Some(node) = lowest_leftmost(path) else { continue };
                if !done.insert(shape) {
                    continue;
                }
                let agree = masters.len() < 2
                    || masters.iter().all(|m| matches!(m.shapes.get(shape), Some(Shape::Path(mp)) if mp.closed && lowest_leftmost(mp) == Some(node)));
                if agree {
                    calls.push((command, json!({"glyph": g, "layer": l, "point": [shape, node]})));
                } else {
                    report.skip(Some(g), Some(l), Some(f.check), Some(fix), format!("path {shape}: the masters disagree on its start node"));
                }
            }
            calls
        }
        _ => match super::audit_fix_glyph::step_calls(fix, font, glyph, layer, findings) {
            Some(step) => {
                for (check, reason) in step.skipped {
                    report.skip(Some(g), Some(l), Some(check), Some(fix), reason);
                }
                held.extend(step.held);
                step.calls
            }
            None => Vec::new(),
        },
    }
}

fn has_components(layer: &Layer) -> bool {
    layer.shapes.iter().any(|x| matches!(x, Shape::Component(_)))
}

/// Whether the layer has components that are not locked.
fn has_free_components(font: &Font, glyph: &str, layer: &str) -> bool {
    find_layer(font, glyph, layer).is_some_and(|(_, layer)| !components_by_lock(layer).0.is_empty())
}

/// A locked component a fix would have changed: the check, the fix, what it would have done, and
/// the component's place among the layer's locked ones, which no fix changes.
pub(super) type Held = (Option<&'static str>, &'static str, &'static str, usize);

/// Lists `held` under the index each component has on the layer as the fixes left it.
fn report_held(font: &Font, glyph: &str, layer: &str, held: &BTreeSet<Held>, report: &mut FixReport) {
    let Some((_, found)) = find_layer(font, glyph, layer) else { return };
    let locked = components_by_lock(found).1;
    for &(check, fix, what, place) in held {
        if let Some(i) = locked.get(place) {
            report.hold("locked", glyph, Some(layer), check, Some(fix), format!("component {i} is locked: unlock it to {what} it"));
        }
    }
}

/// The font-wide facts of a run, as [`AuditContext`] holds them.
pub type Facts = (Option<f64>, Option<CurveType>, bool);

/// How `audit.fix` repairs a layer.
#[derive(Clone, Copy)]
struct How {
    safe_only: bool,
    dry: bool,
    backup: bool,
    facts: Facts,
}

/// Most times `audit.fix` goes through the steps for one glyph.
const MAX_PASSES: usize = 4;

/// What the steps have done to a layer so far.
#[derive(Clone, Default)]
struct Done {
    steps: Vec<Value>,
    /// The id of the copy of the layer as it was.
    backup: Option<String>,
    fixes: HashSet<&'static str>,
}

/// A layer under repair.
struct LayerWork<'g> {
    group: &'g Group,
    /// The checks whose fixes it takes.
    checks: Vec<&'static CheckSpec>,
    told_components: bool,
    held: BTreeSet<Held>,
    done: Done,
}

impl LayerWork<'_> {
    /// The checks that step `n` of [`FIX_ORDER`] repairs. A fix that comes twice in the order comes back only after
    /// steps that can have made its faults anew.
    fn due(&self, n: usize, fix: &str, dry: bool) -> Vec<&'static CheckSpec> {
        let again = FIX_ORDER.iter().take(n).any(|f| *f == fix);
        let made_anew = match fix {
            "correctPathDirection" => self.done.fixes.iter().any(|f| *f != fix),
            _ => self.done.fixes.contains("removeOverlap"),
        };
        if again && (dry || !made_anew) {
            return Vec::new();
        }
        self.checks.iter().copied().filter(|c| c.fix.is_some_and(|f| f.id == fix)).collect()
    }
}

/// The checks of `group` whose fixes may run, the others listed in `report`. When safe fixes run in several passes, a
/// step can bring up faults the layer did not have: the other checks of the run with a safe fix count too, but for those
/// with a result on the ignore list.
fn fixable_checks(run: &Run, group: &Group, how: &How, report: &mut FixReport) -> Vec<&'static CheckSpec> {
    let (g, l) = (group.glyph.as_str(), group.layer.as_str());
    let mut fixes: Vec<&'static CheckSpec> = Vec::new();
    for &id in &group.checks {
        let Some(spec) = run.checks.iter().find(|c| c.id == id) else { continue };
        let reason = match spec.fix {
            None => Some("the check has no automatic fix"),
            Some(fx) if fix_via(&fx).is_none() => Some(NO_FIX_CALL),
            Some(fx) if how.safe_only && !fx.safe => Some("the fix changes the design: give safeOnly: false"),
            Some(_) => None,
        };
        match reason {
            Some(reason) => report.skip(Some(g), Some(l), Some(id), spec.fix.map(|f| f.id), reason),
            None => fixes.push(spec),
        }
    }
    if how.safe_only && !run.by_id && !fixes.is_empty() {
        let others = run.checks.iter().copied().filter(|c| {
            let safe = c.fix.is_some_and(|f| f.safe && FIX_ORDER.contains(&f.id) && fix_via(&f).is_some());
            c.scope == CheckScope::Layer && safe && !group.checks.contains(c.id) && !group.ignored.contains(c.id)
        });
        fixes.extend(others);
    }
    fixes
}

/// Repairs the layers of one glyph, a step of [`FIX_ORDER`] at a time on all of them, so that masters change together.
/// Before each step the layers are checked again. A step the [`Guard`] refuses, or that changes nothing, is taken back.
/// Safe fixes go through the order again until nothing changes any more.
fn fix_glyph(s: &mut Session, run: &Run, groups: &[Group], how: &How, guard: &Guard, report: &mut FixReport) -> Result<()> {
    work::check()?;
    let Some(name) = groups.first().map(|group| group.glyph.as_str()) else { return Ok(()) };
    let Some(glyph) = s.font()?.glyph(name) else { return Ok(()) };
    let locked = glyph.info.locked;
    let mut layers: Vec<LayerWork> = Vec::new();
    for group in groups {
        let checks = fixable_checks(run, group, how, report);
        if checks.is_empty() || find_layer(s.font()?, name, &group.layer).is_none() {
            continue;
        }
        if locked {
            report.hold("locked", name, Some(&group.layer), None, None, EngineError::Locked(name.to_string()).to_string());
            continue;
        }
        layers.push(LayerWork { group, checks, told_components: false, held: BTreeSet::new(), done: Done::default() });
    }
    if layers.is_empty() {
        return Ok(());
    }
    let ids: Vec<&str> = layers.iter().map(|w| w.group.layer.as_str()).collect();
    let before = s.doc()?.font.clone();
    let mut seen: Option<Seen> = None;
    // Before the first step that changed something.
    let mut first: Option<Faults> = None;
    let mut harms: BTreeMap<&'static str, Harm> = BTreeMap::new();
    let passes = if how.safe_only && !how.dry { MAX_PASSES } else { 1 };
    for _ in 0..passes {
        let mut changed = false;
        for (n, fix) in FIX_ORDER.iter().enumerate() {
            work::check()?;
            let font = s.doc()?.font.clone();
            let earlier: Vec<Done> = layers.iter().map(|w| w.done.clone()).collect();
            let earlier_hints = s.begin_step();
            for layer in &mut layers {
                fix_step(s, run, n, layer, how, report)?;
            }
            if how.dry || layers.iter().zip(&earlier).all(|(w, then)| w.done.steps.len() == then.steps.len()) {
                s.end_step(earlier_hints, true);
                continue;
            }
            let now = s.doc()?.font.clone();
            let harm = if ids.iter().all(|id| find_layer(&font, name, id).map(|(_, l)| l) == find_layer(&now, name, id).map(|(_, l)| l)) {
                None
            } else {
                let then = seen.take().unwrap_or_else(|| guard.look(&font, name, &ids));
                first.get_or_insert_with(|| then.faults.clone());
                let after = guard.look(&now, name, &ids);
                // A result of a compiled font can't be looked for again here.
                let mut mended = layers.iter().flat_map(|w| &w.checks).filter(|c| c.fix.is_some_and(|f| f.id == *fix));
                let counts = mended.all(|c| matches!(c.scope, CheckScope::Layer | CheckScope::Glyph));
                let harm = guard.harm(fix, counts, &then, &after);
                if harm.is_none() {
                    harms.remove(fix);
                    seen = Some(after);
                    changed = true;
                    s.end_step(earlier_hints, true);
                    continue;
                }
                seen = Some(then);
                harm
            };
            s.doc_mut()?.font = font;
            s.end_step(earlier_hints, false);
            for (layer, then) in layers.iter_mut().zip(earlier) {
                layer.done = then;
            }
            if let Some(harm) = harm {
                harms.insert(*fix, harm);
            }
        }
        if !changed {
            break;
        }
    }
    alignment_of_file(s, false)?;
    if let (Some(first), Some(last)) = (&first, &seen) {
        report.raise(name, first, &last.faults, &guard.settings);
    }
    for (fix, harm) in harms {
        let checks: BTreeSet<&str> = layers.iter().flat_map(|w| &w.checks).filter(|c| c.fix.is_some_and(|f| f.id == fix)).map(|c| c.id).collect();
        for check in checks {
            // A later step may have repaired it as well.
            let there = layers.iter().any(|w| {
                let spec: Vec<&'static CheckSpec> = w.checks.iter().copied().filter(|c| c.id == check).collect();
                let place = s.font().ok().and_then(|font| Some((font, find_layer(font, name, &w.group.layer)?)));
                place.is_some_and(|(font, (glyph, layer))| !check_again(font, how.facts, glyph, layer, &spec, run, w.group).is_empty())
            });
            // A check that came along with those selected is not one the caller asked for.
            if there && groups.iter().any(|group| group.checks.contains(check)) {
                report.take_back(name, check, fix, harm);
            }
        }
    }
    for layer in layers {
        let id = layer.group.layer.as_str();
        report_held(s.font()?, name, id, &layer.held, report);
        let unchanged = match (find_layer(&before, name, id), find_layer(s.font()?, name, id)) {
            (Some((_, a)), Some((_, b))) => a == b,
            _ => false,
        };
        if unchanged {
            // Several steps can cancel out. The copy of the layer goes too.
            if let Some(backup) = layer.done.backup {
                let font = Arc::make_mut(&mut s.doc_mut()?.font);
                font.glyph_mut(name)?.layers.retain(|l| l.id != backup);
            }
            continue;
        }
        if layer.done.fixes.contains("realignComponents") {
            report.realigned.push((name.to_string(), id.to_string()));
        }
        report.applied.extend(layer.done.steps);
        if let Some(backup) = layer.done.backup {
            report.backups.push(json!({"glyph": name, "layer": id, "backup": backup}));
        }
    }
    Ok(())
}

/// Step `n` of [`FIX_ORDER`] on one layer. One that fails leaves the layer as it was before it, and the layer takes no
/// further step.
fn fix_step(s: &mut Session, run: &Run, n: usize, layer: &mut LayerWork, how: &How, report: &mut FixReport) -> Result<()> {
    let Some(fix) = FIX_ORDER.get(n).copied() else { return Ok(()) };
    let checks = layer.due(n, fix, how.dry);
    if checks.is_empty() {
        return Ok(());
    }
    let (font, done) = (s.doc()?.font.clone(), layer.done.clone());
    let earlier_hints = s.begin_step();
    match run_step(s, run, fix, &checks, layer, how, report) {
        Err(EngineError::Cancelled) => Err(EngineError::Cancelled),
        Err(e) => {
            s.doc_mut()?.font = font;
            s.end_step(earlier_hints, false);
            layer.done = done;
            layer.checks.clear();
            let (g, l) = (layer.group.glyph.as_str(), layer.group.layer.as_str());
            report.skip(Some(g), Some(l), None, Some(fix), format!("the fix failed and changed nothing: {e}"));
            Ok(())
        }
        Ok(()) => {
            s.end_step(earlier_hints, true);
            Ok(())
        }
    }
}

/// Copies the layer to a backup of its master, once, before the first change.
fn back_up(s: &mut Session, group: &Group, how: &How, done: &mut Done) -> Result<()> {
    if how.backup && done.backup.is_none() {
        let r = s.execute("layers.addBackupLayer", &json!({"glyphs": [group.glyph], "master": group.master, "from": group.layer}))?;
        done.backup = r.get("layer").and_then(Value::as_str).map(str::to_string);
    }
    Ok(())
}

/// Runs the commands of `fix` on what `checks` report on the layer now, or lists them when `how.dry`.
fn run_step(
    s: &mut Session,
    run: &Run,
    fix: &'static str,
    checks: &[&'static CheckSpec],
    layer: &mut LayerWork,
    how: &How,
    report: &mut FixReport,
) -> Result<()> {
    let How { safe_only, dry, facts, .. } = *how;
    let group = layer.group;
    let (g, l) = (group.glyph.as_str(), group.layer.as_str());
    let Some(command) = checks.iter().find_map(|c| c.fix.and_then(|f| f.command)) else { return Ok(()) };
    let step =
        |command: &str, params: &Value| json!({"fix": fix, "glyph": g, "layer": l, "master": group.master, "command": command, "params": params});
    alignment_of_file(s, READS_ALIGNMENT.contains(&fix))?;
    // Overlaps of a composite are between outlines it does not own: its components are
    // decomposed, then the outlines united. Locked components stay and are listed.
    if !safe_only && fix == "removeOverlap" {
        let overlapping_composite = {
            let font = s.font()?;
            find_layer(font, g, l)
                .is_some_and(|(glyph, drawn)| has_components(drawn) && !check_again(font, facts, glyph, drawn, checks, run, group).is_empty())
        };
        if overlapping_composite {
            let count = find_layer(s.font()?, g, l).map_or(0, |(_, drawn)| components_by_lock(drawn).1.len());
            layer.held.extend((0..count).map(|place| (None, fix, "decompose", place)));
        }
        if overlapping_composite && has_free_components(s.font()?, g, l) {
            let params = json!({"glyph": g, "layer": l});
            if dry {
                report.planned.push(step("component.decompose", &params));
                report.planned.push(step(command, &json!({"glyph": g, "layer": l, "keepOpenPaths": true, "ignoreLocks": true})));
                return Ok(());
            }
            back_up(s, group, how, &mut layer.done)?;
            for _ in 0..MAX_DECOMPOSE_LEVELS {
                if !has_free_components(s.font()?, g, l) {
                    break;
                }
                s.execute("component.decompose", &params)?;
                layer.done.steps.push(step("component.decompose", &params));
            }
            if has_free_components(s.font()?, g, l) {
                return Err(EngineError::Internal("the layer's components cannot all be decomposed".into()));
            }
        }
    }
    let calls = {
        let font = s.font()?;
        let Some((glyph, drawn)) = find_layer(font, g, l) else { return Ok(()) };
        let found = check_again(font, facts, glyph, drawn, checks, run, group);
        if found.is_empty() {
            return Ok(());
        }
        // The outline steps leave a layer with components alone under safeOnly; the
        // component steps before them may have removed the components.
        if safe_only && !NOT_OUTLINE_STEPS.contains(&fix) && has_components(drawn) {
            // Not for a check that came along with those selected.
            if !layer.told_components && found.iter().any(|f| group.checks.contains(f.check)) {
                report.hold("components", g, Some(l), None, Some(fix), HAS_COMPONENTS);
                layer.told_components = true;
            }
            return Ok(());
        }
        let calls = calls_for(fix, command, font, glyph, drawn, &found, facts.1, report, &mut layer.held);
        if dry {
            for (command, params) in &calls {
                let mut planned = step(command, params);
                if let Some(o) = planned.as_object_mut() {
                    o.insert("results".into(), json!(found.len()));
                }
                report.planned.push(planned);
            }
            return Ok(());
        }
        calls
    };
    if calls.is_empty() {
        return Ok(());
    }
    back_up(s, group, how, &mut layer.done)?;
    for (command, params) in calls {
        s.execute(command, &params)?;
        layer.done.steps.push(step(command, &params));
    }
    layer.done.fixes.insert(fix);
    Ok(())
}

/// What `checks` report on one layer now: layer checks run on the layer, glyph checks on the glyph
/// (their findings about this layer), and the findings of binary and family checks are those of
/// the selection, since the layer cannot be compiled on its own.
fn check_again(font: &Font, facts: Facts, glyph: &Glyph, layer: &Layer, checks: &[&'static CheckSpec], run: &Run, group: &Group) -> Vec<Finding> {
    let ctx = context(font, facts);
    let of = |scope: CheckScope| -> Vec<&'static CheckSpec> { checks.iter().copied().filter(|c| c.scope == scope).collect() };
    let mut found = Vec::new();
    let on_layer = of(CheckScope::Layer);
    if !on_layer.is_empty() {
        found.extend(audit::audit_layer(&ctx, glyph, layer, &on_layer, &run.config).findings);
    }
    let on_glyph = of(CheckScope::Glyph);
    if !on_glyph.is_empty() {
        let services = EngineServices::with_glyph_data(run.data.clone());
        let gctx = audit::GlyphCtx::new(&ctx, glyph, &services);
        let report = audit::audit_glyph(&gctx, &on_glyph, &run.config);
        found.extend(report.findings.into_iter().filter(|f| f.location.layer.is_empty() || f.location.layer == layer.id));
    }
    found.extend(
        group.outside.iter().filter(|f| checks.iter().any(|c| c.id == f.check && !matches!(c.scope, CheckScope::Layer | CheckScope::Glyph))).cloned(),
    );
    found
}

/// An audit context for `font` with the font-wide facts of the run, so a step does not survey the
/// whole font again.
fn context(font: &Font, (grid_step, main_curve, variable): Facts) -> AuditContext<'_> {
    AuditContext::with_facts(font, grid_step, main_curve, variable)
}

// ── audit.list, audit.describe, audit.profile.list ─────────────────────────────────────────────

/// audit.fix carries the check's fix out on the open document or on a compiled font file.
fn fix_available(c: &CheckSpec) -> bool {
    c.fix.as_ref().is_some_and(|f| fix_via(f).is_some() || super::audit_fix_binary::file_fix_command(f.id).is_some())
}

fn list(_: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("audit.list", v)?;
    let profile = profile_param(&p)?;
    let groups = names_from(&p, "groups", &GROUPS)?;
    let scopes = names_from(&p, "scope", &SCOPES)?;
    let fixable = match p.get("fixable") {
        None => None,
        Some(_) => Some(p.bool_or("fixable", false)?),
    };
    let checks: Vec<Value> = CHECKS
        .iter()
        .filter(|c| profile.is_none_or(|pr| pr.includes(c.profile)))
        .filter(|c| groups.as_ref().is_none_or(|g| g.contains(&group_of(c.id))))
        .filter(|c| scopes.as_ref().is_none_or(|s| s.contains(&c.scope.row_scope())))
        .filter(|c| fixable.is_none_or(|f| f == c.fix.is_some()))
        .map(|c| {
            json!({
                "id": c.id,
                "label": c.label,
                "group": group_of(c.id),
                "severity": c.severity.as_str(),
                "scope": c.scope.row_scope(),
                "profile": c.profile.as_str(),
                "fixable": c.fix.is_some(),
                "fix": c.fix.map(|f| f.id),
                "fixAvailable": fix_available(c),
                "description": c.description,
            })
        })
        .collect();
    Ok(json!({ "checks": checks }))
}

fn describe(_: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("audit.describe", v)?;
    let id = p.str("check")?;
    let c = audit::find(id).ok_or_else(|| p.bad(format!("there is no check `{id}`")))?;
    let profiles: Vec<&str> = Profile::ALL.into_iter().filter(|pr| pr.includes(c.profile)).map(Profile::as_str).collect();
    let family = serde_json::to_value(c.family).map_err(|e| EngineError::Internal(e.to_string()))?;
    let thresholds = serde_json::to_value(c.thresholds).map_err(|e| EngineError::Internal(e.to_string()))?;
    let fix = c.fix.map(|f| {
        // What to pass to audit.fix for this check's results: an unsafe fix needs safeOnly off.
        let mut params = json!({"checks": [c.id]});
        if !f.safe
            && let Some(o) = params.as_object_mut()
        {
            o.insert("safeOnly".into(), json!(false));
        }
        json!({
            "id": f.id,
            "command": f.command,
            "via": fix_via(&f),
            "fileCommand": super::audit_fix_binary::file_fix_command(f.id),
            "params": params,
            "available": fix_available(c),
            "safe": f.safe,
            "description": f.description,
        })
    });
    let more_fixes: Vec<Value> = glyphcraft_audit::more_fixes(c.id)
        .map(|f| json!({"id": f.id, "command": f.command, "available": f.command.is_some_and(|cmd| super::registry::find(cmd).is_some()), "safe": f.safe, "description": f.description}))
        .collect();
    let mut codes = c.codes.to_vec();
    if c.capped {
        codes.push(audit::TOO_MANY_RESULTS);
    }
    let mut preconditions = vec![match c.scope {
        CheckScope::Binary => "reads a compiled font: a source's instances are compiled in memory for it".to_string(),
        CheckScope::Family => "reads two or more compiled fonts: a source's instances are compiled in memory for it".to_string(),
        _ => "the source is read as it is: no compile".to_string(),
    }];
    if c.skip_variable {
        preconditions.push("the source has one master: on several masters, whose outlines must match, the heuristic misfires".into());
    }
    preconditions.extend(c.preconditions.iter().map(|p| format!("skipped when {}", p.describe())));
    Ok(json!({
        "id": c.id,
        "label": c.label,
        "description": c.description,
        "group": group_of(c.id),
        "family": family,
        "severity": c.severity.as_str(),
        "scope": c.scope.row_scope(),
        "profile": c.profile.as_str(),
        "profiles": profiles,
        "thresholds": thresholds,
        "codes": codes,
        "fix": fix,
        "moreFixes": more_fixes,
        "preconditions": preconditions,
        "capped": c.capped,
    }))
}

fn profile_list(s: &mut Session, _: &Value) -> Result<Value> {
    let (stored, default, problems) = super::audit_profiles::stored_profiles(s);
    let about = |p: Profile| match p {
        Profile::Outlines => "Per-glyph outline checks of a source; fast enough to run after every edit",
        Profile::Opentype => "Conformance of a compiled font with the OpenType specification",
        Profile::Universal => "Outlines and OpenType, plus practices that hold for any professional font",
        Profile::Strict => "Every check but the legibility ones, house-style and heuristic ones included",
        Profile::Legibility => "Suitability for in-vehicle displays; no other profile runs these checks",
    };
    let mut profiles: Vec<Value> = Profile::ALL
        .into_iter()
        .map(|p| {
            json!({
                "id": p.as_str(),
                "label": p.as_str(),
                "checks": CHECKS.iter().filter(|c| p.includes(c.profile)).count(),
                "builtIn": true,
                "default": p.as_str() == default,
                "description": about(p),
                "store": prof::Store::BuiltIn.as_str(),
            })
        })
        .collect();
    profiles.extend(stored);
    let mut out = json!({ "profiles": profiles });
    if !problems.is_empty()
        && let Value::Object(o) = &mut out
    {
        o.insert("problems".into(), json!(problems));
    }
    Ok(out)
}
