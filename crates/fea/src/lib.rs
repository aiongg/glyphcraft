//! GlyphCraft's feature compiler (L0, standalone): one OpenType feature file, assembled from
//! virtual files, compiled to `GSUB`, `GPOS`, `GDEF`, `BASE` and the values of the table blocks,
//! with generated lookups (kerning, mark attachment, feature variations) inserted where the code
//! asks for them.
//!
//! The compiler is fea-rs 1.0.0 (decision 0002; `docs/plans/M8.md` § 3). fea-rs is built on
//! `write-fonts` 0.52 and the workspace on 0.54, so this crate is the only one that sees 0.52
//! (the renamed `write-fonts-052` dependency). Nothing of fea-rs or of `write-fonts` 0.52 is in
//! the public interface: tables leave as bytes ([`Compiled`]), which the compiler adds with
//! `FontBuilder::add_raw`; generated lookups enter as this crate's own plain data
//! ([`GeneratedLookups`]); variation data enters through the [`FeaVariations`] trait. The two
//! exceptions are [`Tag`] and [`GlyphId16`]: they come from `font-types`, which both
//! `write-fonts` versions share, so they are the workspace's types too.
//!
//! Covers `compile.featureCompilation`, `compile.expandFeatureIncludes`, `compile.layoutPacking`,
//! `fea.*` (M8.2); the output side of
//! `fea.table.*`, `compile.nameFeaOverrides` and `compile.feaTableOverrides` (M8.8).
//!
//! Contract:
//! - [`compile`] takes a [`CompileRequest`]: the files ([`VirtualFiles`]: a root file and the
//!   files it includes, by path, plus an optional folder for includes read from disk), the glyph
//!   order, the generated lookups, the variation data (`None` for a static font) and the
//!   [`Limits`].
//! - Everything in the request is untrusted. Before fea-rs sees it, the request is checked
//!   against the limits: text size, included files and their depth, brace and bracket depth,
//!   then, on fea-rs's parse tree, class sizes, ligature lengths and the rules the code expands
//!   to (counted with saturation). `validate` and `compile` then run on a thread with a
//!   [`STACK_SIZE`] stack on native targets, under the caller's panic guard. On wasm, where a
//!   panic aborts, the same checks run with the lower caps of [`Limits::WASM`].
//! - A failure is a list of [`Diagnostic`]s, each naming a file of the request and a byte range
//!   in it (or no file, for a refusal of the request as a whole). Nothing panics, and a failed
//!   compile returns no tables.
//! - Generated lookups go to fea-rs's feature writer interface: at the `# Automatic Code` marker
//!   of their feature when the code has one, else after the hand-written lookups, as fontc
//!   places them ([`GeneratedLookups::append`] forces the second). A script that the generated
//!   kerning alone gives a `GPOS` record gets the features of the record it hides
//!   (`kerned_scripts.rs`).
//! - `GDEF` comes from the code's `table GDEF` block when it has one ([`Compiled::gdef_from_code`]),
//!   else from the generated glyph classes and carets, as fontc does.
//! - Name ids of 256 and above that the code declares move to start at
//!   [`CompileRequest::first_name_id`], everywhere they are referenced, so they cannot collide
//!   with the source's own names.
//! - With [`CompileRequest::debug_lookups`], [`Compiled::lookup_debug`] holds the place, name and
//!   feature of each lookup, which [`LookupDebug::to_debg`] writes as fontTools feaLib's `Debg`
//!   table (`debug.rs`).
//!
//! - Rules that lose their effect because another rule of the same lookup takes their place are
//!   reported as warnings (`conflicts.rs`).
//! - Code may name glyphs that the source has and the font is made without ([`GlyphOrder::with_left_out`]).
//!   It is compiled with them, so that its errors and its lookups are those of the full font, and then
//!   they go from the tables with what needs them (`cut.rs`). [`Compiled::left_out`] lists the rules that
//!   go, which a pass over the text finds (`left_out.rs`); [`left_out_rules`] gives what that pass would
//!   change in the text, for a source that loses the glyphs. Where the glyphs of both are more than glyph
//!   ids can number, the text is changed before it is compiled instead.
//! - Statements fea-rs does not read are taken out of the code before it runs and applied to what
//!   it builds (`lift.rs`, `base.rs`).
//! - Code that its released version compiles in another way than feaLib and its own later source is
//!   written so that it compiles the same (`dialect.rs`, `dialect_tables.rs`).
//! - fea-rs includes files at the top level and in feature blocks only, and knows a glyph by one
//!   name: the code of other includes is put in place and CIDs are written as names before it runs
//!   (`splice.rs`), and production names are replaced by source names (`alias.rs`).
//!
//! - A variable font: [`FeaVariations`] gives fea-rs the axes, masters and number values, and
//!   resolves the code's variable values (`glyphcraft_features::var_info`, M9.12);
//!   [`GeneratedLookups::feature_variations`] holds the alternate layers' substitutions (M9.8)
//!   and [`Metric`] deltas the variable kerning and marks (M9.9). One variation store holds the
//!   code's and the generated deltas.
//! - Variable values in table blocks (H.fea.1, `var_values.rs`): `hhea`, `vhea` and `OS/2`
//!   fields give their default in the values and their deltas in [`Compiled::metric_variations`];
//!   ligature carets go into `GDEF`'s variation store and `BASE` coordinates into `BASE`'s.
//! - A static font made at a location of the design ([`CompileRequest::instance`]) gets what the
//!   variable font has there: every variable value of the code, in table blocks and in rules, as
//!   its number at the location (`lift.rs`), and the lookups of the `variation` blocks whose
//!   conditions hold (`feature_variations.rs`). Without an instance or axes both are errors.
#![forbid(unsafe_code)]

mod advice;
mod alias;
mod base;
mod check;
mod conflicts;
mod contexts;
mod cut;
#[cfg(test)]
mod cut_tests;
mod debug;
mod diagnostic;
mod dialect;
mod dialect_tables;
mod feature_variations;
mod files;
mod generated;
mod glyphs;
#[cfg(test)]
mod hotconv_tests;
mod joins;
mod kerned_scripts;
mod left_out;
mod lift;
mod limits;
mod output;
mod overflow;
mod overlap;
mod part;
mod provider;
mod records;
mod resolve;
mod revision;
#[cfg(test)]
mod rows_tests;
mod run;
mod splice;
mod split;
#[cfg(test)]
mod static_tests;
mod var_values;
mod variations;

pub use debug::{DEBG_KEY, LookupDebug, LookupOrigin, SourcePlace};
pub use diagnostic::{Diagnostic, Severity};
pub use files::{IncludeCheck, IncludeTexts, VirtualFiles};
pub use generated::{
    Anchor, ClassPair, Condition, ContextRule, FeatureKey, FeatureVariation, GeneratedLookup, GeneratedLookups, GeneratedRules, GlyphClass,
    GlyphPair, LookupFlags, Metric, Region, RegionAxis, Value,
};
pub use glyphs::{GlyphOrder, LeftOutGlyph};
pub use left_out::{Cut, LOOKUP_END, LeftOutRule, SourceCode, left_out_rules};
pub use lift::{AnonymousSpan, anonymous_block, glyph_range};
pub use limits::{
    Limits, MAX_AXES, MAX_DELTAS, MAX_DIAGNOSTICS, MAX_FEATURE_VARIATIONS, MAX_GENERATED_LOOKUPS, MAX_GENERATED_RULES, MAX_GLYPHS, MAX_INCLUDE_DEPTH,
    MAX_INCLUDE_FILES, MAX_LOCATIONS, MAX_NESTING_DEPTH, MAX_OVERLAID_CONDITIONS, MAX_PATH_BYTES, STACK_SIZE,
};
pub use output::{AnonymousBlock, Compiled, FeatureSummary, FirstPass, HeadValues, LayoutTable, MetricsValues, Os2Values, VmtxValues};
pub use part::defines;
pub use resolve::{IncludedFile, included_files, included_paths};
pub use revision::{MAX_REVISION, RevisionRule, VersionBump};
pub use run::beside;
pub use split::lookup_break;
pub use variations::{Axis, FeaVariations, Instance, Location, Part};
pub use write_fonts_052::types::{GlyphId16, Tag};

/// What [`compile`] and [`validate`] work on.
#[derive(Clone, Copy)]
pub struct CompileRequest<'a> {
    pub files: &'a VirtualFiles,
    pub glyph_order: &'a GlyphOrder,
    /// The implicit features (kerning, marks) and feature variations to merge with the code;
    /// `None` adds nothing.
    pub generated: Option<&'a GeneratedLookups>,
    /// Axes, master locations and number values of a variable font; `None` for a static font.
    pub variations: Option<&'a dyn FeaVariations>,
    /// For a static font made at a location of a variable design: where, at which the code's
    /// variable values and condition sets are taken. Not read when [`Self::variations`] is set.
    pub instance: Option<Instance<'a>>,
    /// The first name id free in the font's `name` table: name ids of 256 and above that the
    /// code declares are moved up to start there. 256 moves nothing.
    pub first_name_id: u16,
    /// `false` leaves `GPOS` out of the result (the Edit View preview font, which shapes with
    /// substitutions only).
    pub gpos: bool,
    /// Each run of a feature block's substitutions of one type gets its own lookup, as the
    /// feature file specification groups rules; `false` lets a single substitution join a
    /// neighbouring multiple or ligature substitution's lookup, as fea-rs and feaLib do.
    pub lookup_per_rule_type: bool,
    /// Records where each lookup came from ([`Compiled::lookup_debug`]), for the `Debg` table.
    pub debug_lookups: bool,
    /// The feature blocks whose rules all apply wherever their conditions hold, as those behind the
    /// reference app's `condition` statements do, though the code has them as `variation` blocks. Of
    /// other `variation` blocks, the first that holds is the one a shaper applies.
    pub overlaid: &'a [ConditionBlock],
    /// What the numbers of `FontRevision` statements become, in the included files too (a project
    /// compile).
    pub revision: RevisionRule,
    pub limits: Limits,
}

/// The condition sets of the `variation` blocks one feature block was made into, for
/// [`CompileRequest::overlaid`].
#[derive(Clone, Debug, PartialEq)]
pub struct ConditionBlock {
    pub feature: Tag,
    /// Each a list of `(axis tag, minimum, maximum)` in user coordinates. They are in order: the
    /// first that holds has all the rules of the block that apply there.
    pub regions: Vec<Vec<(Tag, f64, f64)>>,
    /// The languages the code names under these conditions only, though its feature block names them
    /// too: outside the conditions a shaper finds what it does in a font without them.
    pub languages: Vec<ConditionLanguage>,
}

/// A language that only conditions name for a feature ([`ConditionBlock::languages`]).
#[derive(Clone, Debug, PartialEq)]
pub struct ConditionLanguage {
    /// `None` where no `script` statement comes before it: the script of the first language system.
    pub script: Option<Tag>,
    pub language: Tag,
    /// The indexes of the [`ConditionBlock::regions`] whose rules name it.
    pub regions: Vec<usize>,
}

impl<'a> CompileRequest<'a> {
    /// A request for a static font with every table, no generated lookups and the default limits.
    pub fn new(files: &'a VirtualFiles, glyph_order: &'a GlyphOrder) -> Self {
        Self {
            files,
            glyph_order,
            generated: None,
            variations: None,
            instance: None,
            first_name_id: 256,
            gpos: true,
            lookup_per_rule_type: false,
            debug_lookups: false,
            overlaid: &[],
            revision: RevisionRule::default(),
            limits: Limits::default(),
        }
    }
}

/// Compiles the request's files to layout tables. Errors and warnings fea-rs reports, and
/// refusals of the pre-checks, come back as diagnostics; at most [`Limits::diagnostics`] of them.
pub fn compile(req: &CompileRequest) -> Result<Compiled, Vec<Diagnostic>> {
    COMPILES.with(|n| n.set(n.get().saturating_add(1)));
    compiled(run::run(req, run::Mode::Build)?)
}

/// The code of a request read once, for a first pass and the compile that follows it: what [`first_pass`] and
/// [`compile`] give, for less than the two together. The request's generated lookups are not used.
pub struct Prepared<'a>(run::Ready<'a>);

impl<'a> Prepared<'a> {
    pub fn new(req: &CompileRequest<'a>) -> Result<Self, Vec<Diagnostic>> {
        run::Ready::for_both(req).map(Self)
    }

    /// [`first_pass`] of the request.
    pub fn first_pass(&self) -> Result<FirstPass, Vec<Diagnostic>> {
        first(self.0.run(run::Mode::FirstPass, None)?)
    }

    /// [`compile`] of the request with these generated lookups.
    pub fn compile(&self, generated: Option<&GeneratedLookups>) -> Result<Compiled, Vec<Diagnostic>> {
        COMPILES.with(|n| n.set(n.get().saturating_add(1)));
        compiled(self.0.compile(generated)?)
    }
}

fn compiled(output: run::Output) -> Result<Compiled, Vec<Diagnostic>> {
    match output {
        run::Output::Compiled(compiled) => Ok(*compiled),
        run::Output::FirstPass(_) => Err(vec![Diagnostic::request(Severity::Error, "the compiler stopped early")]),
    }
}

fn first(output: run::Output) -> Result<FirstPass, Vec<Diagnostic>> {
    match output {
        run::Output::FirstPass(first) => Ok(*first),
        run::Output::Compiled(_) => Err(vec![Diagnostic::request(Severity::Error, "the compiler stopped early")]),
    }
}

thread_local! {
    static COMPILES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// How many times [`compile`] has been called on this thread: a test hook for callers that
/// must compile the code once per edit. [`first_pass`] and [`validate`] are not counted.
pub fn compiles_on_this_thread() -> u64 {
    COMPILES.with(std::cell::Cell::get)
}

/// The rules of the code that can never match because an earlier rule of their lookup matches
/// wherever they would, as warnings (`glyphcraft-cli features lint --warnings all`). Contextual
/// and `ignore` rules are compared. Empty for code that does not parse, which [`compile`] and
/// [`validate`] report.
pub fn unreachable_rules(req: &CompileRequest) -> Vec<Diagnostic> {
    match run::run(req, run::Mode::Unreachable) {
        Ok(run::Output::Compiled(compiled)) => compiled.warnings,
        _ => Vec::new(),
    }
}

/// What of the request's files is not the feature language: the errors of the parse alone. What the code names and
/// nothing defines, a glyph, a class or a lookup, is none of them.
pub fn unreadable(req: &CompileRequest) -> Vec<Diagnostic> {
    match run::run(req, run::Mode::Parse) {
        Ok(_) => Vec::new(),
        Err(diagnostics) => diagnostics,
    }
}

/// Parses and validates the request's files and compiles `GSUB` alone, without the generated
/// lookups: what the feature writers read from the code before [`compile`] merges their lookups
/// (fontc's first pass). The request's generated lookups are not used.
pub fn first_pass(req: &CompileRequest) -> Result<FirstPass, Vec<Diagnostic>> {
    first(run::run(req, run::Mode::FirstPass)?)
}

/// Parses and validates the request's files without building tables: the diagnostics
/// [`compile`] would report about the code itself (`font.features.listErrors`). A list without
/// errors means the code is valid.
pub fn validate(req: &CompileRequest) -> Vec<Diagnostic> {
    match run::run(req, run::Mode::Validate) {
        Ok(run::Output::Compiled(compiled)) => compiled.warnings,
        Ok(run::Output::FirstPass(first)) => first.warnings,
        Err(diagnostics) => diagnostics,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_fails_with_a_message_not_a_panic() {
        let files = VirtualFiles::new("features.fea", "feature liga { sub f i by f_x; } liga;").unwrap();
        let order = GlyphOrder::new(vec![".notdef".into(), "f".into(), "i".into(), "f_i".into()]).unwrap();
        let result = compile(&CompileRequest::new(&files, &order));
        assert!(result.is_err_and(|d| !d.is_empty()));
    }
}
