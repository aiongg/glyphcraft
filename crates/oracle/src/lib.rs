//! The oracle harness (L3): GlyphCraft's compiled font compared, table by table, with a reference
//! compiler's build of the same source.
//!
//! A run ([`check`]) builds the source both ways with the same options and a fixed timestamp
//! (GlyphCraft through a closure the caller supplies, the reference through [`tools`]), reads both
//! fonts back and compares them normalised ([`compare`]). Each table comes out identical,
//! equivalent (it differs only where normalisation allows), coverage-equal (outline tables only:
//! some glyphs differ in their points but cover the same pixels), allowed (every difference is on
//! the allow-list, [`allow`]), different, or skipped (outside the comparison: signatures, and the
//! variation tables against a variable reference, which [`variable`] compares at locations). A
//! table only one font has, or that cannot be read, is different. `GSUB`, `GPOS`, `GDEF` and
//! `BASE` are compared lookup by lookup (`layout`). Variable
//! fonts and static instances have runs of their own ([`variable::check_variable`],
//! [`variable::check_instances`]). Differences in how the two programs read the source, such
//! as a different glyph set or order, are reported apart as source-reading findings.
//!
//! The reference compilers are optional: when one is missing, [`tools::locate`] says so and the
//! caller skips. Both fonts are untrusted input to the comparison; every count read from them is
//! capped and nothing here panics.
#![forbid(unsafe_code)]

pub mod allow;
pub mod cache;
mod cff;
mod color;
pub mod compare;
pub mod corpus;
pub mod evaluate;
pub mod filter_param;
pub mod gftools;
mod layout;
pub mod outline;
pub mod report;
mod rule_order;
pub mod tools;
mod values;
pub mod variable;
pub mod versions;

#[cfg(test)]
mod decoded_tests;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Serialize;

pub use allow::AllowList;
pub use tools::{Built, Flavour, Hint, Oracle, ToolFlags};

/// The default `SOURCE_DATE_EPOCH` of a comparison (2023-11-14). Timestamps are removed before
/// comparing; a fixed value keeps both builds reproducible.
pub const DEFAULT_TIMESTAMP: i64 = 1_700_000_000;
/// The default time limit for one reference build.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(300);
/// How many differences per table a report shows by default.
pub const DEFAULT_SHOWN: usize = 5;

/// How a table compares.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    /// The same bytes (for `head`, apart from the checksum and the dates).
    Identical,
    /// Different bytes, the same content once normalised.
    Equivalent,
    /// An outline table whose glyphs are all equivalent or, where their points differ, cover
    /// the same pixels ([`outline::coverage_equal`]). Used where both sides removed overlaps.
    #[serde(rename = "coverage-equal")]
    CoverageEqual,
    /// Different, and every difference is on the allow-list.
    Allowed,
    Different,
    /// Not compared; the note says why.
    Skipped,
}

impl Status {
    pub fn name(self) -> &'static str {
        match self {
            Status::Identical => "identical",
            Status::Equivalent => "equivalent",
            Status::CoverageEqual => "coverage-equal",
            Status::Allowed => "allowed",
            Status::Different => "different",
            Status::Skipped => "skipped",
        }
    }
}

/// One normalised difference: a key naming the field, record or glyph, and the two values.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Difference {
    pub key: String,
    pub ours: String,
    pub theirs: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TableResult {
    pub tag: String,
    pub status: Status,
    /// The first differences not on the allow-list.
    pub differences: Vec<Difference>,
    /// How many differences there were before the allow-list.
    pub count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Reasons of the allow-list entries that matched.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub allowed: Vec<String>,
    /// Numbers (from 1, in file order) of the allow-list entries that matched, so a run over the
    /// corpus shows which entries no difference uses.
    #[serde(rename = "allowedEntries", skip_serializing_if = "Vec::is_empty")]
    pub allowed_entries: Vec<usize>,
    /// For an outline table (`glyf`, `CFF `): how the glyphs both fonts have compared.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub glyphs: Option<GlyphCounts>,
}

/// How the outlines of the glyphs both fonts have compared, before the allow-list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GlyphCounts {
    pub compared: usize,
    /// The same segments within half a unit, start points free.
    pub same: usize,
    /// Different segments, the same rendered coverage.
    pub coverage_equal: usize,
    pub different: usize,
    /// Of `same`, the glyphs forgiven by the off-by-one budget.
    #[serde(skip_serializing_if = "is_zero")]
    pub off_by_one: usize,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

impl GlyphCounts {
    fn add(&mut self, o: &GlyphCounts) {
        self.compared += o.compared;
        self.same += o.same;
        self.coverage_equal += o.coverage_equal;
        self.different += o.different;
        self.off_by_one += o.off_by_one;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FindingKind {
    /// The fonts have different glyphs.
    GlyphSet,
    /// The same glyphs in a different order.
    GlyphOrder,
}

/// A difference in how the two programs read the source, not in how they compile it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Finding {
    pub kind: FindingKind,
    pub message: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Outcome {
    Compared,
    /// The reference compiler failed, or its font cannot be read; GlyphCraft's build is not
    /// compared.
    ReferenceFailed,
    /// GlyphCraft's build failed, or its font cannot be read.
    GlyphcraftFailed,
    BothFailed,
    /// GlyphCraft cannot build this kind of font yet; the reference build was still tried.
    NotCompared,
    /// GlyphCraft's font has the hash `--expect-hash` named: nothing was built by the reference
    /// compiler or compared, and the caller's earlier result stands.
    Unchanged,
}

/// Everything a comparison of one source found.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceReport {
    pub source: String,
    pub oracle: Oracle,
    pub flavour: Flavour,
    pub outcome: Outcome,
    /// Why a build failed or was not made.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub messages: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reference: Option<Built>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub source_reading: Vec<Finding>,
    pub tables: Vec<TableResult>,
    /// The SHA-256 of GlyphCraft's font, in hex, when it was built (static comparison).
    #[serde(rename = "glyphcraftSha256", skip_serializing_if = "Option::is_none")]
    pub glyphcraft_sha256: Option<String>,
}

impl SourceReport {
    /// Does any table differ beyond the allow-list?
    pub fn has_differences(&self) -> bool {
        self.tables.iter().any(|t| t.status == Status::Different)
    }
}

/// GlyphCraft's side of a comparison.
#[derive(Clone, Debug, Default)]
pub struct Ours {
    pub bytes: Vec<u8>,
    pub warnings: Vec<String>,
    pub hint: Hint,
}

/// Why GlyphCraft's side has no font.
#[derive(Clone, Debug, PartialEq)]
pub enum OursError {
    /// GlyphCraft does not build this yet (the message says when it will). The hint still helps
    /// pick the reference build.
    Unsupported {
        message: String,
        hint: Hint,
    },
    Failed(String),
}

/// How the reference font is built.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// The reference compiler run directly.
    #[default]
    Default,
    /// Through gftools' builder with a gftools configuration file ([`gftools`]).
    Gftools,
}

impl Mode {
    pub fn parse(s: &str) -> Option<Mode> {
        match s {
            "default" => Some(Mode::Default),
            "gftools" => Some(Mode::Gftools),
            _ => None,
        }
    }
}

/// Which builds a run with a kept folder makes again (`--rebuild`); the others are reused from
/// the folder when an earlier run left them there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Rebuild {
    #[default]
    Both,
    Ours,
    Reference,
    None,
}

impl Rebuild {
    pub fn parse(s: &str) -> Option<Rebuild> {
        match s {
            "both" => Some(Rebuild::Both),
            "ours" => Some(Rebuild::Ours),
            "reference" => Some(Rebuild::Reference),
            "none" => Some(Rebuild::None),
            _ => None,
        }
    }

    fn reuses_ours(self) -> bool {
        matches!(self, Rebuild::Reference | Rebuild::None)
    }

    fn reuses_reference(self) -> bool {
        matches!(self, Rebuild::Ours | Rebuild::None)
    }
}

/// The options of a run beyond the compiler, its flavour and its folders. The default is a
/// plain comparison: both fonts built, the reference compiler's own defaults for overlaps,
/// direction and names, no off-by-one budget, Extension wrappers removed.
#[derive(Clone, Debug, Default)]
pub struct RunOptions {
    pub mode: Mode,
    /// The gftools configuration file (`--config`); `None` in gftools mode looks for
    /// `config.yaml` or `config.yml` beside the source.
    pub config: Option<PathBuf>,
    /// gftools' executable, in gftools mode.
    pub gftools: Option<PathBuf>,
    pub rebuild: Rebuild,
    /// Builds are kept in a cache (`--cache`): with [`Rebuild::Both`], a reference build made
    /// with the same settings from the same source files is reused.
    pub cached: bool,
    /// Percent of the reference's outline points ([`compare::CompareOptions`]).
    pub off_by_one_budget: f64,
    /// The hash of GlyphCraft's font from an earlier run ([`Outcome::Unchanged`]).
    pub expect_hash: Option<String>,
    pub no_production_names: bool,
    /// Remove overlaps in static fonts on both sides; `None`: as the reference compiler does by
    /// default ([`Oracle::removes_overlaps`]).
    pub remove_overlaps: Option<bool>,
    pub keep_direction: bool,
    /// Compare Extension wrappers of lookups instead of removing them.
    pub extensions: bool,
}

/// How to run a comparison.
#[derive(Clone, Debug)]
pub struct Settings {
    pub oracle: Oracle,
    pub flavour: Flavour,
    /// The reference compiler's executable ([`tools::locate`]).
    pub tool: PathBuf,
    pub timestamp: i64,
    pub timeout: Duration,
    /// Keep both builds in a folder per source under this one; without it they go to a
    /// temporary folder that is removed afterwards.
    pub keep: Option<PathBuf>,
    /// Differences shown per table.
    pub shown: usize,
    pub allow: AllowList,
    pub options: RunOptions,
}

impl Settings {
    /// Are overlaps removed from static fonts, on both sides?
    pub fn removes_overlaps(&self) -> bool {
        self.options.remove_overlaps.unwrap_or_else(|| self.oracle.removes_overlaps())
    }

    pub fn compare_options(&self) -> compare::CompareOptions {
        compare::CompareOptions {
            outlines: compare::Outlines::removed(self.removes_overlaps()),
            off_by_one_budget: self.options.off_by_one_budget,
            extensions: self.options.extensions,
        }
    }

    pub fn tool_flags(&self) -> ToolFlags {
        ToolFlags {
            keep_direction: self.options.keep_direction,
            no_production_names: self.options.no_production_names,
            keep_overlaps: !self.removes_overlaps(),
        }
    }
}

/// Compares `source` built by GlyphCraft (`ours`) and by the reference compiler. `label` names
/// the source in the report and in allow-list matches.
///
/// With a kept folder, builds an earlier run left there are reused as
/// [`RunOptions::rebuild`] and [`RunOptions::cached`] say ([`cache`]).
pub fn check(source: &Path, label: &str, settings: &Settings, ours: impl FnOnce() -> Result<Ours, OursError>) -> SourceReport {
    let mut report = SourceReport {
        source: label.to_string(),
        oracle: settings.oracle,
        flavour: settings.flavour,
        outcome: Outcome::Compared,
        messages: Vec::new(),
        reference: None,
        notes: Vec::new(),
        source_reading: Vec::new(),
        tables: Vec::new(),
        glyphcraft_sha256: None,
    };
    let options = &settings.options;
    let ext = settings.flavour.extension();
    let (path, remove) = work_path(settings, label);
    let kept = settings.keep.is_some();
    let key = if kept { cache::key(settings, source) } else { String::new() };
    // A reference build to reuse: any the folder has when the run asks for one, else (a cache)
    // only one made with the same settings from the same source files.
    let earlier = if kept { cache::load_reference(&path) } else { None };
    let reuse_reference = match &earlier {
        Some(record) if options.rebuild.reuses_reference() => Some(record.clone()),
        Some(record) if options.cached && options.rebuild == Rebuild::Both && record.key == key => Some(record.clone()),
        _ => None,
    };
    let reuse_ours = kept && options.rebuild.reuses_ours();
    let keep_file = |name: &str| {
        let is_ours = cache::is_ours_file(name, ext);
        (reuse_ours && is_ours) || (reuse_reference.is_some() && !is_ours)
    };
    let work = match prepare_work(path, remove, &keep_file) {
        Ok(w) => w,
        Err(e) => {
            report.outcome = Outcome::ReferenceFailed;
            report.messages.push(e);
            return report;
        }
    };
    let ours = match reuse_ours.then(|| cache::load_ours(&work.path, ext)).flatten() {
        Some(o) => {
            report.notes.push("GlyphCraft's font reused from an earlier run".into());
            Ok(o)
        }
        None => ours(),
    };
    let hint = match &ours {
        Ok(o) => o.hint.clone(),
        Err(OursError::Unsupported { hint, .. }) => hint.clone(),
        Err(OursError::Failed(_)) => Hint::default(),
    };
    if let Ok(o) = &ours {
        let hash = cache::sha256_hex(&o.bytes);
        if kept && let Err(e) = cache::save_ours(&work.path, ext, o, &hash) {
            report.notes.push(e);
        }
        let unchanged = options.expect_hash.as_deref().is_some_and(|h| h.eq_ignore_ascii_case(&hash));
        report.glyphcraft_sha256 = Some(hash);
        if unchanged {
            report.outcome = Outcome::Unchanged;
            report.notes.push("GlyphCraft's font has the expected hash: not compared".into());
            return report;
        }
    }
    let request = tools::Request {
        oracle: settings.oracle,
        tool: &settings.tool,
        source,
        flavour: settings.flavour,
        work_dir: &work.path,
        timestamp: settings.timestamp,
        timeout: settings.timeout,
        hint: &hint,
        flags: settings.tool_flags(),
    };
    let mut built = match reuse_reference {
        Some(record) => {
            report.notes.push(if record.key == key {
                "the reference build was reused from an earlier run".to_string()
            } else {
                "the reference build was reused from an earlier run with other settings or older source files".to_string()
            });
            record.result()
        }
        None => {
            let built = match options.mode {
                Mode::Default => tools::build(&request),
                Mode::Gftools => gftools::build(&request, options),
            };
            if kept && let Err(e) = cache::save_reference(&work.path, &key, &built) {
                report.notes.push(e);
            }
            built
        }
    };
    let compare_options = settings.compare_options();
    if let (Ok(o), Ok(b)) = (&ours, &mut built)
        && !b.alternatives.is_empty()
    {
        closest_master(&o.bytes, b, &compare_options);
    }
    let reference = built.as_ref().ok().and_then(|b| std::fs::read(&b.path).ok());
    report.outcome = match (&ours, &built) {
        (Err(OursError::Unsupported { .. }), _) => Outcome::NotCompared,
        (Ok(_), Ok(_)) => Outcome::Compared,
        (Ok(_), Err(_)) => Outcome::ReferenceFailed,
        (Err(_), Ok(_)) => Outcome::GlyphcraftFailed,
        (Err(_), Err(_)) => Outcome::BothFailed,
    };
    match &ours {
        Ok(o) => report.notes.extend(o.warnings.iter().map(|w| format!("GlyphCraft: {w}"))),
        Err(OursError::Unsupported { message: m, .. } | OursError::Failed(m)) => report.messages.push(format!("GlyphCraft: {m}")),
    }
    match built {
        Ok(b) => {
            report.notes.extend(b.notes.iter().cloned());
            report.reference = Some(b);
        }
        Err(e) => report.messages.push(e),
    }
    if let (Ok(o), Some(theirs)) = (&ours, &reference) {
        match compare::compare_opts(&o.bytes, theirs, &compare_options) {
            Ok(c) => {
                report.notes.extend(c.notes);
                report.source_reading = c.source_reading;
                report.tables = c.tables;
                apply_allow(&mut report.tables, &settings.allow, settings.oracle.name(), label);
                for t in &mut report.tables {
                    t.differences.truncate(settings.shown);
                }
            }
            Err(e) => {
                report.outcome = unread(&o.bytes, theirs);
                report.messages.push(e);
            }
        }
    } else if report.outcome == Outcome::Compared {
        report.outcome = Outcome::ReferenceFailed;
        report.messages.push("the reference font cannot be read back".into());
    }
    report
}

/// The outcome of a comparison that failed: the side whose font cannot be read.
pub(crate) fn unread(ours: &[u8], theirs: &[u8]) -> Outcome {
    let reads = |bytes: &[u8]| skrifa::FontRef::new(bytes).is_ok();
    match (reads(ours), reads(theirs)) {
        (false, true) => Outcome::GlyphcraftFailed,
        (true, false) => Outcome::ReferenceFailed,
        _ => Outcome::BothFailed,
    }
}

/// Of masters that share a name, the file whose font differs least from ours (fewest differing
/// tables, then fewest differences) becomes `built.path`. The note names the choice.
fn closest_master(ours: &[u8], built: &mut tools::Built, options: &compare::CompareOptions) {
    let candidates: Vec<PathBuf> = std::iter::once(built.path.clone()).chain(built.alternatives.iter().cloned()).collect();
    let distance = |path: &PathBuf| {
        let theirs = std::fs::read(path).ok()?;
        let c = compare::compare_opts(ours, &theirs, options).ok()?;
        let different: Vec<&TableResult> = c.tables.iter().filter(|t| t.status == Status::Different).collect();
        Some((different.len(), different.iter().map(|t| t.count).sum::<usize>()))
    };
    // Ties keep the earlier file, the first master of the name.
    let best = candidates.iter().filter_map(|p| distance(p).map(|d| (d, p))).min_by_key(|(d, _)| *d).map(|(_, p)| p.clone());
    let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if let Some(best) = best {
        built.notes.push(format!("{} masters share the name of {}; compared with the closest, {}", candidates.len(), name(&built.path), name(&best)));
        built.path = best;
    }
}

/// Marks a different table "allowed" when the allow-list accepts every difference, and drops
/// the accepted ones from the rest.
pub fn apply_allow(tables: &mut [TableResult], allow: &AllowList, oracle: &str, source: &str) {
    for t in tables.iter_mut().filter(|t| t.status == Status::Different) {
        let mut reasons: Vec<String> = Vec::new();
        let mut entries: Vec<usize> = Vec::new();
        let tag = t.tag.trim_end().to_string();
        t.differences.retain(|d| match allow.find(oracle, source, &tag, d) {
            Some((n, e)) => {
                if !reasons.contains(&e.reason) {
                    reasons.push(e.reason.clone());
                }
                if !entries.contains(&n) {
                    entries.push(n);
                }
                false
            }
            None => true,
        });
        // A table with more differences than were kept cannot be shown to be fully allowed.
        if t.differences.is_empty() && t.count <= compare::MAX_KEPT {
            t.status = Status::Allowed;
        }
        t.allowed = reasons;
        entries.sort_unstable();
        t.allowed_entries = entries;
    }
}

/// A work folder, removed on drop unless it is kept.
pub(crate) struct Work {
    path: PathBuf,
    remove: bool,
}

impl Drop for Work {
    fn drop(&mut self) {
        if self.remove {
            // Best effort: a temporary folder left behind is not an error worth reporting.
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }
}

pub(crate) fn work_dir(settings: &Settings, label: &str) -> Result<Work, String> {
    let (path, remove) = work_path(settings, label);
    prepare_work(path, remove, &|_| false)
}

/// The work folder of `label` and whether it is removed afterwards.
fn work_path(settings: &Settings, label: &str) -> (PathBuf, bool) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    match &settings.keep {
        Some(root) => (root.join(slug(label)), false),
        None => (std::env::temp_dir().join(format!("glyphcraft-oracle-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed))), true),
    }
}

/// Creates the work folder `path`, emptied of everything an earlier run left there but the
/// entries `keep` names.
fn prepare_work(path: PathBuf, remove: bool, keep: &dyn Fn(&str) -> bool) -> Result<Work, String> {
    if path.is_dir() {
        // Outputs of an earlier run would be mistaken for this one's.
        let entries = std::fs::read_dir(&path).map_err(|e| format!("cannot clear {}: {e}", path.display()))?;
        for entry in entries.flatten() {
            if keep(&entry.file_name().to_string_lossy()) {
                continue;
            }
            let p = entry.path();
            let gone = if p.is_dir() { std::fs::remove_dir_all(&p) } else { std::fs::remove_file(&p) };
            gone.map_err(|e| format!("cannot clear {}: {e}", p.display()))?;
        }
    } else if path.exists() {
        std::fs::remove_file(&path).map_err(|e| format!("cannot clear {}: {e}", path.display()))?;
    }
    std::fs::create_dir_all(&path).map_err(|e| format!("cannot create {}: {e}", path.display()))?;
    Ok(Work { path, remove })
}

/// A folder name for a source label.
pub(crate) fn slug(label: &str) -> String {
    let s: String = label.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '.' { c } else { '_' }).take(150).collect();
    if s.trim_matches(['.', '_']).is_empty() { "source".into() } else { s }
}

/// Counts of table outcomes over the compared sources.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Counts {
    pub identical: usize,
    pub equivalent: usize,
    pub coverage_equal: usize,
    pub allowed: usize,
    pub different: usize,
    pub skipped: usize,
}

/// A run over several sources, summed up.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub sources: usize,
    pub compared: usize,
    pub reference_built: usize,
    pub glyphcraft_built: usize,
    /// Compared sources with a source-reading finding.
    pub source_reading: usize,
    /// Per table tag, over the compared sources whose fonts have the table.
    pub tables: BTreeMap<String, Counts>,
    /// Per outline table tag, the glyphs compared over the compared sources.
    pub glyphs: BTreeMap<String, GlyphCounts>,
}

pub fn summarise(reports: &[SourceReport]) -> Summary {
    let mut s = Summary { sources: reports.len(), ..Default::default() };
    for r in reports {
        if r.reference.is_some() {
            s.reference_built += 1;
        }
        if matches!(r.outcome, Outcome::Compared | Outcome::ReferenceFailed | Outcome::Unchanged) {
            s.glyphcraft_built += 1;
        }
        if r.outcome != Outcome::Compared {
            continue;
        }
        s.compared += 1;
        if !r.source_reading.is_empty() {
            s.source_reading += 1;
        }
        for t in &r.tables {
            let c = s.tables.entry(t.tag.clone()).or_default();
            match t.status {
                Status::Identical => c.identical += 1,
                Status::Equivalent => c.equivalent += 1,
                Status::CoverageEqual => c.coverage_equal += 1,
                Status::Allowed => c.allowed += 1,
                Status::Different => c.different += 1,
                Status::Skipped => c.skipped += 1,
            }
            if let Some(g) = &t.glyphs {
                s.glyphs.entry(t.tag.clone()).or_default().add(g);
            }
        }
    }
    s
}

/// One source's report as text.
pub fn render(r: &SourceReport) -> String {
    let mut out = String::new();
    let outcome = match r.outcome {
        Outcome::Compared => "compared",
        Outcome::ReferenceFailed => "reference build failed",
        Outcome::GlyphcraftFailed => "GlyphCraft build failed",
        Outcome::BothFailed => "both builds failed",
        Outcome::NotCompared => "not compared",
        Outcome::Unchanged => "unchanged",
    };
    let _ = writeln!(out, "{}  [{} .{}] {outcome}", r.source, r.oracle.name(), r.flavour.extension());
    for m in &r.messages {
        let _ = writeln!(out, "  ! {m}");
    }
    for n in &r.notes {
        let _ = writeln!(out, "  note: {n}");
    }
    for f in &r.source_reading {
        let _ = writeln!(out, "  source reading: {}", f.message);
    }
    for t in &r.tables {
        let mut line = format!("  {:<5} {}", t.tag.trim_end(), t.status.name());
        if t.status == Status::Different {
            let _ = write!(line, " ({})", t.count);
        }
        if let Some(n) = &t.note {
            let _ = write!(line, "  [{n}]");
        }
        let _ = writeln!(out, "{line}");
        for d in &t.differences {
            let _ = writeln!(out, "        {}: {} | reference: {}", d.key, d.ours, d.theirs);
        }
        if t.status == Status::Allowed {
            for reason in &t.allowed {
                let _ = writeln!(out, "        allowed: {reason}");
            }
        }
    }
    out
}

/// A summary as a text table.
pub fn render_summary(s: &Summary) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "{} sources: reference built {}, GlyphCraft built {}, compared {}; {} with a source-reading difference",
        s.sources, s.reference_built, s.glyphcraft_built, s.compared, s.source_reading
    );
    let _ = writeln!(
        out,
        "{:<6} {:>9} {:>10} {:>14} {:>7} {:>9} {:>7}",
        "table", "identical", "equivalent", "coverage-equal", "allowed", "different", "skipped"
    );
    let mut tags: Vec<&String> = s.tables.keys().collect();
    let rank = |t: &str| compare::CORE.iter().position(|c| *c == t).unwrap_or(compare::CORE.len());
    tags.sort_by_key(|t| (rank(t), (*t).clone()));
    for tag in tags {
        if let Some(c) = s.tables.get(tag) {
            let _ = writeln!(
                out,
                "{:<6} {:>9} {:>10} {:>14} {:>7} {:>9} {:>7}",
                tag.trim_end(),
                c.identical,
                c.equivalent,
                c.coverage_equal,
                c.allowed,
                c.different,
                c.skipped
            );
        }
    }
    for (tag, g) in &s.glyphs {
        let _ = writeln!(
            out,
            "{} glyphs: {} compared, {} same{}, {} coverage-equal, {} different (before the allow-list)",
            tag.trim_end(),
            g.compared,
            g.same,
            if g.off_by_one > 0 { format!(" ({} off by one within the budget)", g.off_by_one) } else { String::new() },
            g.coverage_equal,
            g.different
        );
    }
    out
}
