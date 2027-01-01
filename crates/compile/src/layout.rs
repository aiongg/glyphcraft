//! The layout stage (M8.7): the font's feature code for one target compiled through
//! `glyphcraft_fea` with the generated kerning and mark attachment, giving `GSUB`, `GPOS`,
//! `GDEF`, `BASE` and the table-block values (`docs/plans/M8.md` § 4, M8.7 and M8.8).
//!
//! Covers the `GSUB`, `GPOS` and `GDEF` tables, `compile.featureWriterModes`,
//! `compile.skipFeatures`, `compile.kernQuantisation`,
//! `implicit.markerMissing`, `implicit.markZeroWidth`, `Keep Kerning in one Lookup`,
//! `Use Extension Kerning`, `MakeOTF Compatibility Mode`.
//!
//! The stage runs after the glyph order, as fontc runs it:
//!
//! 1. The entries: the automatic ones the font has regenerated for the target's glyph set
//!    (`glyphcraft_features::auto::update`), unless the target's Update Features parameter is
//!    off or DisableAllAutomaticBehaviour on; Update adds no entry here, and a warning names the
//!    replacements the font loses by that (`lost_rules`). Then the instance parameters (Add, Replace
//!    and Remove Classes, Prefixes and Features).
//!    A UFO master with a feature file of its own compiles that file, a static instance the file of
//!    the default source of its part of the discrete axes, and a variable font the masters' files
//!    merged (`glyphcraft_features::per_master`).
//! 2. Tokens, lowering and assembly into one feature file (`glyphcraft_features::assemble`). The
//!    code may name every glyph of the source. The tables compiled from it lose those this font is made
//!    without and the rules that need them (`compile.rulesWithoutGlyphs`), and a warning lists the rules.
//! 3. The first pass (`glyphcraft_fea::first_pass`): `GSUB` alone, the code's language systems
//!    and the features it declares with or without an `# Automatic Code` marker.
//! 4. The implicit features (`glyphcraft_features::implicit`): the kern writer with the code's
//!    language systems and its `GSUB` closure, the mark writer registered for the language
//!    systems. A generated feature the code declares without a marker is not generated
//!    (`implicit.markerMissing`); a hand-written `kern` entry gets the marker at its end when
//!    assembled.
//!    A master with contextual anchors (`glyphcraft_features::marks::contextual`) gets the mark
//!    writer's features as feature code, appended to the file, instead of generated lookups.
//! 5. The compile (`glyphcraft_fea::compile`), which merges the generated lookups at the markers
//!    or after the code's lookups.
//!
//! A compile error in steps 2, 3 or 5 stops the export with the diagnostics mapped to the
//! entries ([`CompileError::Features`]), as fontc stops. A writer that reaches one of its caps is
//! left out with a warning. The code's name IDs start above the source's, and the table-block
//! values are applied after the table builders (`crate::layout_tables`).

use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

use glyphcraft_fea::{CompileRequest, Compiled as FeaCompiled, Diagnostic, GlyphOrder, LeftOutRule, Severity};
use glyphcraft_features::assemble::{Assembly, ExpandedLines};
use glyphcraft_features::implicit::{ImplicitRequest, generated};
use glyphcraft_features::marks::contextual as contextual_marks;
use glyphcraft_features::marks::{MarkLimits, MarkRequest};
use glyphcraft_features::optical::BoundsTarget;
use glyphcraft_features::per_master::{self, MasterCode};
use glyphcraft_features::{
    EntryDiagnostic, EntryKind, FEATURE_WRITERS_KEY, KernRequest, MasterValues, SourceMap, Target, append_tags, unknown_writers,
};
use glyphcraft_model::cid::CidFont;
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Features, Font, Params, Resolved, ResolvedGlyph, Snippet, SourceFormat, is_ufo_family, param_flag};
use glyphcraft_spacing::kerning::{Direction, KernIndex};

use crate::CompileError;
use crate::export_params::{ExportEdits, automatic_disabled};

/// The parameter that turns the regeneration of automatic feature code off.
pub(crate) const UPDATE_FEATURES: &str = "Update Features";

/// The parameter that merges the generated kerning lookups.
const KEEP_KERNING_IN_ONE_LOOKUP: &str = "Keep Kerning in one Lookup";

fn flag(resolved: &Resolved, name: &str) -> bool {
    resolved.params.get(name).and_then(param_flag) == Some(true)
}

/// How the layout stage runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayoutOptions {
    /// Regenerate the automatic entries for the target's glyph set before compiling (the
    /// handbook's behaviour; the Update Features parameter turns it off).
    pub regenerate_automatic: bool,
    /// Compile `GPOS`; `false` for the Edit View preview font, which shapes with substitutions
    /// only.
    pub gpos: bool,
    /// Add the generated kerning and mark attachment.
    pub implicit: bool,
    /// Each run of substitutions of one type gets its own lookup
    /// ([`glyphcraft_fea::CompileRequest::lookup_per_rule_type`]; a project compile). The
    /// target's MakeOTF Compatibility Mode parameter turns it on as well
    /// ([`crate::makeotf::compatibility_mode`]).
    pub lookup_per_rule_type: bool,
    /// What the code's `FontRevision` numbers become ([`glyphcraft_fea::CompileRequest::revision`]).
    pub revision: glyphcraft_fea::RevisionRule,
    /// Also build the `Debg` table: for each lookup of `GSUB` and `GPOS`, the place in the
    /// assembled code, its name and a feature that uses it
    /// ([`glyphcraft_fea::CompileRequest::debug_lookups`]). The generated kerning and mark
    /// lookups are part of the compile, so their indexes are the table's; they have no place.
    pub debug_lookups: bool,
    /// Keep what the generated lookups were made from ([`LiveInputs`]), for a font that is kept
    /// current ([`crate::live`]). Needs `debug_lookups`.
    pub keep_inputs: bool,
}

/// What the generated lookups of a compile were made from.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LiveInputs {
    pub generated: glyphcraft_fea::GeneratedLookups,
    pub kern_scripts: Option<glyphcraft_features::KernScripts>,
    pub kern_tags: glyphcraft_features::KernTags,
    pub mark_tags: glyphcraft_features::marks::MarkTags,
    /// The glyph classes of the code's `table GDEF` block.
    pub gdef_classes: Option<std::collections::BTreeMap<glyphcraft_fea::GlyphId16, glyphcraft_fea::GlyphClass>>,
    /// Some positions stand in feature code made from the drawings: contextual marks, optical bounds.
    pub written_as_code: bool,
}

impl Default for LayoutOptions {
    fn default() -> Self {
        Self {
            regenerate_automatic: true,
            gpos: true,
            implicit: true,
            lookup_per_rule_type: false,
            revision: glyphcraft_fea::RevisionRule::default(),
            debug_lookups: false,
            keep_inputs: false,
        }
    }
}

/// The layout stage's result.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LayoutTables {
    /// The tables as bytes and the table-block values.
    pub compiled: FeaCompiled,
    /// The compiler's warnings, mapped to the entries.
    pub diagnostics: Vec<EntryDiagnostic>,
    /// The features the code declares in top-level blocks, each once in code order; the other
    /// features of `compiled` were generated.
    pub declared: Vec<glyphcraft_fea::Tag>,
    /// The `Debg` table, when [`LayoutOptions::debug_lookups`] asked for it. A lookup of the
    /// entries is placed in the assembled code ([`LayoutTables::assembled_code`]), named
    /// `features.fea`; an included file is named as the code names it.
    pub debg: Option<Vec<u8>>,
    /// The assembled feature code ([`LayoutTables::assembled_code`]).
    pub(crate) code: Option<String>,
    pub(crate) inputs: Option<Box<LiveInputs>>,
}

impl LayoutTables {
    /// The feature code the compiler read for this target: the source's entries after the
    /// automatic code was regenerated and the instance parameters applied, with the code of
    /// contextual mark attachment appended. The generated kerning and mark lookups are merged
    /// as lookups, not as code, so they are not in it. `None` when the target has no code.
    pub fn assembled_code(&self) -> Option<&str> {
        self.code.as_deref()
    }

    /// Takes out `GSUB`, `GPOS`, `GDEF` and the `Debg` table that describes their lookups. What
    /// the code's other table blocks set stays.
    pub(crate) fn drop_opentype(&mut self) {
        self.compiled.gsub = None;
        self.compiled.gpos = None;
        self.compiled.gdef = None;
        self.debg = None;
    }

    /// The tables to add to the font as compiled, by tag: the layout tables, the code's whole
    /// `BASE` and `STAT` blocks, and `Debg` when it was asked for.
    pub fn tables(&self) -> Vec<(glyphcraft_fea::Tag, &[u8])> {
        let c = &self.compiled;
        [(b"BASE", &c.base), (b"Debg", &self.debg), (b"GDEF", &c.gdef), (b"GPOS", &c.gpos), (b"GSUB", &c.gsub), (b"STAT", &c.stat)]
            .into_iter()
            .filter_map(|(tag, bytes)| Some((glyphcraft_fea::Tag::new(tag), bytes.as_deref()?)))
            .collect()
    }
}

/// Another master of a variable font: its id and its glyphs after the glyph stages, by name.
pub struct OtherMaster<'a> {
    pub id: &'a str,
    pub glyphs: std::collections::HashMap<&'a str, &'a ResolvedGlyph>,
}

/// What a variable font's layout stage reads beyond the origin: the masters and their model,
/// the other masters' glyphs and each glyph's sources for the anchors, and the alternate layers'
/// feature variations.
pub struct VariableLayout<'a> {
    pub layout: &'a glyphcraft_features::var_layout::VarLayout,
    pub masters: Vec<OtherMaster<'a>>,
    pub designspace: &'a glyphcraft_interp::Designspace,
    /// What the feature code is read against: the axes and masters of `designspace`.
    pub feature_axes: &'a glyphcraft_features::fea_variable::FeatureAxes,
    /// The sources of each glyph of the source font, by name.
    pub glyph_sources: &'a std::collections::HashMap<String, glyphcraft_interp::GlyphSources>,
    /// Where glyphs have intermediate layers, in the order of `layout`'s intermediate locations.
    pub locations: Vec<glyphcraft_interp::Location>,
    pub alternates: Option<&'a crate::var::featvar::AlternateRules>,
    /// The first name ID above the axis, instance and `STAT` names, which are allocated before
    /// the layout stage as fontc allocates them: the code's own names start at or above it.
    pub first_name_id: u16,
}

/// The feature code of one master put together ([`glyphcraft_features::assemble`]) with the values of
/// [`crate::token_values`], for a preview font of the same font and master. It is used where the entries to compile are
/// these; another font, an instance or a variable font puts its own together.
#[derive(Clone, Default)]
pub struct AssembledCode(Option<Arc<(Features, String, Arc<Assembly>)>>);

impl AssembledCode {
    pub fn new(entries: &Features, master: &str, assembly: Arc<Assembly>) -> Self {
        Self(Some(Arc::new((entries.clone(), master.to_string(), assembly))))
    }

    fn of(&self, entries: &Features, master: &str) -> Option<&Arc<Assembly>> {
        self.0.as_deref().filter(|(made_of, at, _)| at == master && made_of == entries).map(|(_, _, assembly)| assembly)
    }
}

/// What is handed on changes no result.
impl PartialEq for AssembledCode {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl std::fmt::Debug for AssembledCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AssembledCode")
    }
}

/// What the layout stage reads.
pub struct LayoutInput<'a> {
    /// The source the target was resolved from (its entries, kerning, anchors and number
    /// values); `None` for a resolved font compiled on its own, which has no feature code.
    pub font: Option<&'a Font>,
    /// The font with every glyph of the source, when `font` holds only some of them.
    pub whole: Option<&'a Font>,
    /// The glyph database for token values, Update and the mark writer.
    pub data: Option<&'a GlyphData>,
    pub resolved: &'a Resolved,
    /// The final glyph order.
    pub order: &'a [ResolvedGlyph],
    /// The export parameters' renames, so the kerning finds renamed glyphs.
    pub edits: &'a ExportEdits,
    /// The first name ID free in the source's names: the code's name IDs of 256 and above move
    /// up to start there (M8.8). 256 moves nothing.
    pub first_name_id: u16,
    /// The folder `include` statements are read from (the source's folder).
    pub include_dir: Option<&'a Path>,
    /// Which included files on disk may be read; `None` reads any.
    pub include_check: Option<&'a glyphcraft_fea::IncludeCheck>,
    /// Texts that stand for included files on disk.
    pub include_texts: &'a glyphcraft_fea::IncludeTexts,
    /// The variable font's masters (`resolved` is the origin's): the generated kerning and mark
    /// positions vary with them. `None` for a static font.
    pub variable: Option<&'a VariableLayout<'a>>,
    /// The source's axes and the target's internal location for the variable feature syntax,
    /// when `font` is an interpolated instance font that no longer holds them.
    pub feature_axes: Option<&'a (glyphcraft_features::fea_variable::FeatureAxes, Vec<f64>)>,
    /// The glyphs of `font` that were made of alternate layers, by their parent.
    pub alternates: &'a glyphcraft_features::Alternates,
    /// The code of `font` at the target, where it is put together already.
    pub assembled: Option<&'a AssembledCode>,
}

/// Whether an export with `params` writes the automatic feature code anew. A UFO's is compiled as it stands.
pub fn updates_features(params: &Params) -> bool {
    params.get(UPDATE_FEATURES).and_then(param_flag) != Some(false) && !automatic_disabled(params)
}

/// Whether an export with `params` writes the automatic ones of `entries`, of a source of `format`, anew.
pub(crate) fn writes_anew(entries: &Features, format: SourceFormat, params: &Params) -> bool {
    let has_automatic = entries.prefixes.iter().chain(&entries.classes).chain(&entries.features).any(|e| e.automatic);
    has_automatic && updates_features(params) && !is_ufo_family(format)
}

/// The entries compiled for `input`'s target: the automatic ones regenerated (unless off), then
/// the instance parameters applied.
fn entries(input: &LayoutInput, font: &Font, opts: &LayoutOptions, warnings: &mut Vec<String>) -> Result<Features, CompileError> {
    let resolved = input.resolved;
    let mut entries: Features = (*font.features).clone();
    let mut anew = None;
    if opts.regenerate_automatic
        && writes_anew(&entries, resolved.format, &resolved.params)
        && let Some(data) = input.data
    {
        let names: Vec<String> = input.order.iter().map(|g| g.name.clone()).collect();
        match glyphcraft_features::auto::AutoContext::from_font(font, data, Some(&names))
            .and_then(|cx| glyphcraft_features::auto::refresh(&entries, &cx).map(|report| (report, cx)))
        {
            Ok((report, cx)) => {
                entries = report.features;
                anew = Some((cx, data));
            }
            Err(e) => warnings.push(format!("the automatic feature code was compiled as stored: it could not be regenerated: {e}")),
        }
    }
    if resolved.format == SourceFormat::Native
        && updates_features(&resolved.params)
        && let Some(data) = input.data
        && let Err(e) = add_vertical_forms(&mut entries, font, data, input.order)
    {
        warnings.push(format!("the forms for columns were left out of the font: {e}"));
    }
    let entries = glyphcraft_features::params::apply_instance_params(&entries, &resolved.params).map_err(|e| request_error(e.to_string()))?;
    if let Some((cx, data)) = &anew {
        crate::lost_rules::warn(font, data, resolved, &entries, cx, warnings);
    }
    Ok(entries)
}

/// The editor puts a glyph ending in `.vert` into a column by itself. An export does the same with the `vert` and `vrt2` that
/// Update would write, for a font that has neither in any form, switched off and in its own code included.
fn add_vertical_forms(
    entries: &mut Features,
    font: &Font,
    data: &GlyphData,
    order: &[ResolvedGlyph],
) -> Result<(), glyphcraft_features::FeatureError> {
    const TAGS: [&str; 2] = ["vert", "vrt2"];
    let has = entries.features.iter().any(|f| TAGS.contains(&f.name.as_str()))
        || entries.prefixes.iter().chain(&entries.features).any(|f| TAGS.iter().any(|tag| f.code.contains(&format!("feature {tag}"))));
    if has || !order.iter().any(|g| g.name.ends_with(".vert")) {
        return Ok(());
    }
    let names: Vec<String> = order.iter().map(|g| g.name.clone()).collect();
    let cx = glyphcraft_features::auto::AutoContext::from_font(font, data, Some(&names))?;
    for tag in TAGS {
        if let Some(code) = glyphcraft_features::auto::generated_code(&cx, EntryKind::Feature, tag)? {
            let at = glyphcraft_features::auto::place_of(&entries.features, EntryKind::Feature, tag);
            entries.features.insert(at, Snippet { name: tag.to_owned(), code, automatic: true, ..Snippet::default() });
        }
    }
    Ok(())
}

/// A tag's four bytes, padded with spaces.
fn tag_bytes(tag: &str) -> [u8; 4] {
    let mut out = [b' '; 4];
    for (slot, b) in out.iter_mut().zip(tag.bytes()) {
        *slot = b;
    }
    out
}

fn request_note(message: String) -> EntryDiagnostic {
    EntryDiagnostic { place: None, diagnostic: Diagnostic::request(Severity::Error, message) }
}

fn request_error(message: String) -> CompileError {
    CompileError::Features(vec![EntryDiagnostic { place: None, diagnostic: Diagnostic::request(Severity::Error, message) }])
}

/// A warning of the compiler as one line, naming the entry it is in.
fn describe(entries: &Features, d: &EntryDiagnostic) -> String {
    let place = d.place.as_ref().and_then(|p| {
        let (list, kind) = match p.entry.kind {
            EntryKind::Prefix => (&entries.prefixes, "prefix"),
            EntryKind::Class => (&entries.classes, "class"),
            EntryKind::Feature => (&entries.features, "feature"),
        };
        list.get(p.entry.index).map(|e| if e.name.is_empty() { format!(" (in a {kind})") } else { format!(" (in {kind} {})", e.name) })
    });
    format!("feature code: {}{}", d.message(), place.unwrap_or_default())
}

/// Most rules that warning lists.
const MAX_LISTED_RULES: usize = 100;

/// Whether `warning` is the one about the rules a font lost with the glyphs it is made without.
pub fn tells_rules_left_out(warning: &str) -> bool {
    let line = warning.lines().next().unwrap_or_default();
    line.split(' ').next().and_then(|count| count.parse().ok()).is_some_and(|count| left_out_line(count) == line)
}

/// The first line of the warning of [`rules_left_out`], each form a whole text for the translators.
fn left_out_line(count: usize) -> String {
    match count {
        1 => "1 rule left out: it needs glyphs that aren't exported".to_string(),
        n => format!("{n} rules left out: they need glyphs that aren't exported"),
    }
}

/// One warning about `rules`, which the tables do not have: how many, then a line for each with its
/// place and what it lacks.
fn rules_left_out(entries: &Features, map: &SourceMap, rules: &[LeftOutRule]) -> Option<String> {
    if rules.is_empty() {
        return None;
    }
    let mut text = left_out_line(rules.len());
    for rule in rules.iter().take(MAX_LISTED_RULES) {
        text.push('\n');
        // Text a pass wrote has no place in the entries.
        if let Some(place) = map.locate(&rule.file, rule.span.clone()) {
            let (list, kind) = match place.entry.kind {
                EntryKind::Prefix => (&entries.prefixes, "prefix"),
                EntryKind::Class => (&entries.classes, "class"),
                EntryKind::Feature => (&entries.features, "feature"),
            };
            if let Some(entry) = list.get(place.entry.index) {
                let line = entry.code.get(..place.range.start).map_or(0, |before| before.matches('\n').count()).saturating_add(1);
                let name = if entry.name.is_empty() { String::new() } else { format!(" {}", entry.name) };
                text.push_str(&format!("{kind}{name}, line {line}: "));
            }
        }
        text.push_str(&format!("{} ({})", rule.text, rule.needs.join(", ")));
    }
    if rules.len() > MAX_LISTED_RULES {
        text.push_str(&format!("\nand {} more", rules.len().saturating_sub(MAX_LISTED_RULES)));
    }
    Some(text)
}

/// The warning about the rules of `font` that need one of the glyphs `missing`, for a font whose layout tables are not built as
/// a whole. `None` when there are none, or when the code cannot be read, which its own check reports.
pub fn rules_without(font: &Font, data: &GlyphData, missing: &HashSet<&str>) -> Option<String> {
    if missing.is_empty() {
        return None;
    }
    let mut font = font.clone();
    let features = Arc::make_mut(&mut font.features);
    for group in [&mut features.classes, &mut features.prefixes, &mut features.features] {
        group.retain(|entry| !entry.disabled);
    }
    let rules = glyphcraft_features::left_out::take_out(&font, Some(data), missing).ok()?.rules;
    if rules.is_empty() {
        return None;
    }
    let mut text = left_out_line(rules.len());
    for rule in rules.iter().take(MAX_LISTED_RULES) {
        text.push_str(&format!("\n{}: {}", rule.place, rule.rule));
    }
    if rules.len() > MAX_LISTED_RULES {
        text.push_str(&format!("\nand {} more", rules.len().saturating_sub(MAX_LISTED_RULES)));
    }
    Some(text)
}

/// The warning about the rules that the variable font of `glyphs`, made at `resolved`'s master of `font`,
/// loses with the other glyphs of `font` (what [`build`] warns of), without its other tables. `None` when
/// there are none, or when the code does not compile, which its own check reports.
pub(crate) fn rules_left_out_of(
    font: &Font,
    resolved: &Resolved,
    glyphs: Vec<ResolvedGlyph>,
    variable: &VariableLayout<'_>,
    options: &crate::Options,
) -> Option<String> {
    let data = crate::compile_glyph_data(options);
    let input = LayoutInput {
        font: Some(font),
        whole: None,
        data: data.as_deref(),
        resolved,
        order: &glyphs,
        edits: &ExportEdits::default(),
        first_name_id: 256,
        include_dir: options.feature_dir.as_deref(),
        include_check: options.include_check.as_ref(),
        include_texts: &options.include_texts,
        variable: Some(variable),
        feature_axes: None,
        alternates: &options.alternates,
        assembled: None,
    };
    let mut warnings = Vec::new();
    build(&input, &LayoutOptions { gpos: false, implicit: false, ..LayoutOptions::default() }, &mut warnings).ok()?;
    warnings.into_iter().find(|warning| tells_rules_left_out(warning))
}

/// Compiles the feature code of `input`'s target with the generated kerning and mark
/// attachment. A source without feature code, kerning or anchors gives no tables.
pub fn build(input: &LayoutInput, opts: &LayoutOptions, warnings: &mut Vec<String>) -> Result<LayoutTables, CompileError> {
    let resolved = input.resolved;
    let names: Vec<String> = input.order.iter().map(|g| g.name.clone()).collect();
    let mut glyph_order = GlyphOrder::new(names.clone()).map_err(|d| CompileError::Features(vec![EntryDiagnostic { place: None, diagnostic: d }]))?;
    // The code may name a glyph by its production name, and by its CID in a CID-keyed font.
    glyph_order = glyph_order.with_production_names(input.order.iter().filter_map(|g| g.production_name.as_deref().map(|p| (g.name.as_str(), p))));
    match input.font.map(CidFont::read) {
        Some(Ok(Some(cid))) => {
            let cids = cid.cid_map();
            let sources = input.edits.source_names();
            glyph_order = glyph_order.with_cids(names.iter().filter_map(|n| {
                let source = sources.get(n.as_str()).copied().unwrap_or(n.as_str());
                cids.get(source).map(|&c| (n.as_str(), c))
            }));
        }
        Some(Err(e)) => warnings.push(format!("the feature code cannot name glyphs by CID: the CID-keyed data cannot be read: {e}")),
        _ => {}
    }
    if let Some(font) = input.whole.or(input.font) {
        glyph_order = glyphcraft_features::left_out::with_left_out(glyph_order, font, input.data, &input.edits.renamed);
    }

    // Steps 1 and 2: the assembled code, when the source has any.
    let mut entries = Features::default();
    let mut assembly: Option<Arc<Assembly>> = None;
    // The optical bounds (`lfbd`, `rtbd`), added as entries unless the code writes them.
    let optical = match input.font.filter(|_| opts.gpos && opts.implicit) {
        Some(font) => {
            let sources = input.edits.source_names();
            let glyphs: Vec<(&str, &str)> = names.iter().map(|n| (n.as_str(), sources.get(n.as_str()).copied().unwrap_or(n.as_str()))).collect();
            let target = input.variable.map_or(BoundsTarget::Master(&resolved.master), |v| BoundsTarget::Variable(v.feature_axes));
            glyphcraft_features::optical::bounds_features(font, &glyphs, target, warnings)
        }
        None => Vec::new(),
    };
    let has_optical = !optical.is_empty();
    // The masters of a designspace may have feature files of their own.
    let own_code = input.font.and_then(|font| {
        let code = match input.variable {
            Some(variable) => {
                let merged = per_master::merge(font, variable.layout);
                warnings.extend(merged.warnings);
                merged.code?
            }
            None => {
                let master = font.master(&resolved.master).ok()?;
                match per_master::master_code(font, master) {
                    MasterCode::Own(code) => code.to_string(),
                    MasterCode::Outdated => {
                        warnings.push(per_master::outdated_warning(font, master));
                        return None;
                    }
                    MasterCode::Shared => return None,
                }
            }
        };
        let mut font = font.clone();
        font.features = Arc::new(per_master::features_of(&code));
        Some(font)
    });
    // A font made here needs no feature code of its own to get the forms for columns.
    let columns = resolved.format == SourceFormat::Native && input.order.iter().any(|g| g.name.ends_with(".vert"));
    if let Some(font) = own_code.as_ref().or(input.font).filter(|f| !f.features.is_empty() || !optical.is_empty() || columns) {
        match input.data {
            Some(data) => {
                entries = self::entries(input, font, opts, warnings)?;
                crate::export_params::warn_morx_prefix(&entries, &resolved.params, warnings);
                crate::info::expand_feature_labels(font, resolved, &mut entries, warnings);
                glyphcraft_features::optical::add_missing(&mut entries, optical);
                // The document's own values: none of an instance, a variable font or a master with code of its own.
                let known = input.assembled.filter(|_| {
                    own_code.is_none()
                        && input.variable.is_none()
                        && input.feature_axes.is_none()
                        && automatic_disabled(&resolved.params) == automatic_disabled(&font.info.params)
                });
                let known = known.and_then(|known| known.of(&entries, &resolved.master));
                let mut values = MasterValues::new(font, data, &resolved.master)
                    .map_err(|e| request_error(e.to_string()))?
                    .with_anchors(crate::marks::token_anchors(font, data, &resolved.params));
                if let Some((axes, location)) = input.feature_axes {
                    values = values.with_feature_axes(axes.clone(), location.clone());
                }
                let target = match input.variable {
                    Some(variable) => {
                        values = values.for_design(variable.feature_axes);
                        Target::Variable
                    }
                    None => Target::Master(resolved.master.clone()),
                };
                let assembled = match known
                    .map_or_else(|| glyphcraft_features::assemble(font, &entries, &target, &values).map(Arc::new), |known| Ok(Arc::clone(known)))
                {
                    Ok(a) => a,
                    Err(glyphcraft_features::FeatureError::Code(found)) => return Err(CompileError::Features(found)),
                    Err(e) => return Err(request_error(e.to_string())),
                };
                if !assembled.files.root_text().trim().is_empty() {
                    assembly = Some(assembled);
                }
            }
            None => warnings.push("the feature code was not compiled: the glyph database could not be read".into()),
        }
    }
    let empty_map = SourceMap::new();
    let map = assembly.as_ref().map_or(&empty_map, |a| &a.map);
    // Errors first, so the summary names one.
    let mapped = |mut found: Vec<Diagnostic>| {
        found.sort_by_key(|d| !d.is_error());
        CompileError::Features(map.map_all(found))
    };
    let empty_files = glyphcraft_fea::VirtualFiles::new(glyphcraft_features::assemble::ROOT_FILE, "").map_err(|d| mapped(vec![d]))?;
    let mut files = assembly.as_ref().map_or_else(|| empty_files.clone(), |a| a.files.clone());
    if let Some(dir) = input.include_dir {
        files = files.with_include_dir(dir.to_path_buf());
    }
    if let Some(check) = input.include_check {
        files = files.with_include_check(check.clone());
    }
    files = files.with_include_texts(input.include_texts.clone());

    // The variable font's axes, masters and number values, for the code's variable syntax.
    let variable_features = match (input.variable, input.font) {
        (Some(variable), Some(font)) => {
            let made = glyphcraft_features::var_info::VariableFeatures::new(font, variable.layout, variable.feature_axes);
            Some(made.map_err(|e| request_error(e.to_string()))?)
        }
        _ => None,
    };
    // A static font of a design with axes: the axes and its location, at which the code's
    // variable values and condition sets are read.
    let static_location = match (input.variable, input.font) {
        (None, Some(font)) if !font.axes.is_empty() || input.feature_axes.is_some() => {
            let (axes, design) = match input.feature_axes {
                Some((axes, design)) => (axes.clone(), design.clone()),
                None => {
                    let axes = glyphcraft_features::fea_variable::FeatureAxes::from_font(font);
                    let master = font.master(&resolved.master).ok();
                    let design = (0..axes.axes.len())
                        .map(|i| master.map_or_else(|| glyphcraft_model::axes::design_value(&[], i), |m| m.location.design(&font.axes, i)))
                        .collect();
                    (axes, design)
                }
            };
            glyphcraft_features::var_info::StaticLocation::new(&axes, &design)
        }
        _ => None,
    };
    if let Some(assembly) = &assembly {
        warnings.extend(assembly.warnings.iter().map(|d| describe(&entries, d)));
    }

    // Step 3: what the writers read from the code.
    let overlaid = assembly.as_ref().map(|a| a.conditions.clone()).unwrap_or_default();
    let mut request = CompileRequest::new(&files, &glyph_order);
    request.overlaid = &overlaid;
    request.gpos = opts.gpos;
    request.debug_lookups = opts.debug_lookups;
    request.lookup_per_rule_type = opts.lookup_per_rule_type || crate::makeotf::compatibility_mode(resolved);
    request.first_name_id = input.first_name_id;
    request.revision = opts.revision;
    request.variations = variable_features.as_ref().map(|v| v as &dyn glyphcraft_fea::FeaVariations);
    request.instance = static_location.as_ref().map(|at| at.instance());
    // The code is read once for this pass and for step 5.
    let prepared = match &assembly {
        Some(_) => Some(glyphcraft_fea::Prepared::new(&request).map_err(mapped)?),
        None => None,
    };
    let first = match &prepared {
        Some(prepared) => prepared.first_pass().map_err(mapped)?,
        None => glyphcraft_fea::FirstPass::default(),
    };
    // A writer in append mode adds its lookups whatever the code declares.
    let setting = input.font.and_then(|font| {
        font.info.user_data.get(FEATURE_WRITERS_KEY).or_else(|| font.master(&resolved.master).ok()?.user_data.get(FEATURE_WRITERS_KEY))
    });
    let append = append_tags(setting);
    if opts.implicit {
        warnings.extend(unknown_writers(setting));
    }
    let declared_without_marker: Vec<String> = first.features.iter().filter(|(_, marker)| !marker).map(|(t, _)| t.to_string()).collect();
    let removed = glyphcraft_features::params::removed_features(&entries, &resolved.params);
    let mut declared: Vec<&str> = declared_without_marker.iter().map(|t| t.trim_end()).filter(|t| !append.contains(t)).collect();
    // A feature the instance removes is not generated either.
    declared.extend(removed.iter().map(String::as_str));

    // Step 4: the implicit features.
    let mut generated_lookups = glyphcraft_fea::GeneratedLookups::default();
    let mut contextual = None;
    let mut kept = None;
    if opts.implicit {
        if let Some(font) = input.whole.or(input.font) {
            let exported = names.iter().map(String::as_str).collect();
            warnings.extend(crate::lost_kerning::warning(font, &exported, &input.edits.renamed));
        }
        let index = input.font.map(KernIndex::new);
        let sources = input.edits.source_names();
        let kern_glyphs = crate::kern::glyphs(input.order, &sources, first.gdef_classes.as_ref());
        let kern_request = match (input.font, &index) {
            (Some(font), Some(index)) => {
                let has_kerning = [Direction::Ltr, Direction::Rtl, Direction::Vertical]
                    .into_iter()
                    .any(|d| index.table(d, &resolved.master).is_ok_and(|t| t.pairs().next().is_some()))
                    // The index holds no pair of a group only this master has.
                    || glyphcraft_interp::kern_groups::own_kern_groups(font, &resolved.master).is_some()
                    || !font.kerning.context.is_empty();
                has_kerning.then(|| KernRequest {
                    font,
                    index,
                    master: &resolved.master,
                    glyphs: &kern_glyphs,
                    tags: crate::kern::tags(font, &resolved.master, &declared, flag(resolved, KEEP_KERNING_IN_ONE_LOOKUP), warnings),
                    limits: crate::kern::limits(),
                    language_systems: &first.language_systems,
                    gsub: first.gsub.as_deref(),
                    variable: input.variable.map(|v| v.layout),
                    alternates: Some(input.alternates),
                })
            }
            _ => None,
        };
        let systems: Vec<(String, String)> = first.language_systems.iter().map(|(s, l)| (s.to_string(), l.to_string())).collect();
        let mark_input = crate::marks::input(input.font, input.data, resolved, input.order, &sources, systems, input.variable, warnings);
        let any_anchor = mark_input.glyphs.iter().any(|g| g.anchors.iter().any(|m| !m.anchors.is_empty()));
        let mark_tags = match input.font {
            Some(font) => crate::marks::tags(font, &resolved.master, any_anchor, &declared, warnings),
            None => glyphcraft_features::marks::MarkTags::default(),
        };
        let mut mark_request =
            MarkRequest { input: &mark_input, master: &resolved.master, tags: mark_tags, limits: MarkLimits::default(), gsub: first.gsub.as_deref() };
        // Contextual anchors (M8.21): the mark writer's features become code appended to the file;
        // in a variable font with an anchor value per source (H2.ot.5).
        if let Some(font) = input.font.filter(|_| opts.gpos) {
            let pairs: Vec<(&str, &str)> = names.iter().map(|n| (n.as_str(), sources.get(n.as_str()).copied().unwrap_or(n.as_str()))).collect();
            let classes = contextual_marks::classes_in(&files);
            let others: Vec<MarkRequest> = input
                .variable
                .map(|v| v.layout.masters().iter().skip(1).map(|m| MarkRequest { master: &m.id, ..mark_request }).collect())
                .unwrap_or_default();
            let variable = input.variable.map(|v| contextual_marks::VariableMarks { layout: v.layout, others: &others });
            contextual = contextual_marks::for_master(font, input.data, &mark_request, &pairs, classes.as_ref(), variable, warnings);
        }
        if let Some(found) = &contextual {
            mark_request.tags = found.tags_left(mark_request.tags);
        }
        let variable = input.variable.map(|v| v.layout);
        let implicit = generated(&ImplicitRequest { kern: kern_request.as_ref(), marks: Some(&mark_request), variable });
        warnings.extend(implicit.warnings);
        generated_lookups = implicit.lookups;
        if opts.keep_inputs
            && let Some(font) = input.font
        {
            let one_lookup = flag(resolved, KEEP_KERNING_IN_ONE_LOOKUP);
            let kern_tags = crate::kern::tags(font, &resolved.master, &declared, one_lookup, &mut Vec::new());
            kept = Some((kern_tags, mark_request.tags, implicit.kern_scripts));
        }
        generated_lookups.axes = input.variable.map(|v| v.layout.axes().to_vec()).unwrap_or_default();
        generated_lookups.append = append.iter().map(|t| glyphcraft_fea::Tag::new(&tag_bytes(t))).collect();
    }
    // The alternate layers' substitutions, merged into the code's `GSUB` by fea-rs.
    if let Some(variable) = input.variable {
        if let Some(alternates) = variable.alternates {
            // One entry per feature of a record, side by side: fea-rs gives every record to the
            // union of the entries' features, and the provider merges the repeats.
            generated_lookups.feature_variations = alternates
                .variations(&names)?
                .into_iter()
                .flat_map(|v| {
                    let conditions: Vec<glyphcraft_fea::Condition> =
                        v.conditions.iter().map(|&(axis, min, max)| glyphcraft_fea::Condition { axis, min, max }).collect();
                    v.tags.into_iter().map(move |tag| glyphcraft_fea::FeatureVariation {
                        tag,
                        conditions: conditions.clone(),
                        substitutions: v.substitutions.clone(),
                    })
                })
                .collect();
        }
        if generated_lookups.axes.is_empty() {
            generated_lookups.axes = variable.layout.axes().to_vec();
        }
    }
    let live_inputs = |generated: glyphcraft_fea::GeneratedLookups| {
        kept.map(|(kern_tags, mark_tags, kern_scripts)| {
            Box::new(LiveInputs {
                generated,
                kern_scripts,
                kern_tags,
                mark_tags,
                gdef_classes: first.gdef_classes.clone(),
                written_as_code: contextual.is_some() || has_optical,
            })
        })
    };
    if assembly.is_none() && generated_lookups.is_empty() && contextual.is_none() {
        return Ok(LayoutTables { inputs: live_inputs(generated_lookups), ..LayoutTables::default() });
    }
    let code = match (&assembly, &contextual) {
        (Some(a), Some(found)) => Some(format!("{}\n{}", a.expanded_text(), found.code)),
        (Some(a), None) => Some(a.expanded_text()),
        (None, Some(found)) => Some(found.code.clone()),
        (None, None) => None,
    };

    // Step 5: the compile.
    let contextual_files = match &contextual {
        Some(found) => Some(contextual_marks::with_code(&files, &found.code).map_err(|d| mapped(vec![d]))?),
        None => None,
    };
    let mut request = CompileRequest { files: contextual_files.as_ref().unwrap_or(&files), ..request };
    request.generated = (!generated_lookups.is_empty()).then_some(&generated_lookups);
    let result = match prepared.as_ref().filter(|_| contextual.is_none()) {
        Some(prepared) => prepared.compile(request.generated),
        None => glyphcraft_fea::compile(&request),
    };
    let mut compiled = result.map_err(|found| {
        let overflow = found.iter().any(|d| d.message.starts_with("the GPOS table could not be written"));
        let mut error = mapped(found);
        if overflow
            && opts.gpos
            && !flag(resolved, crate::kern_ext::USE_EXTENSION_KERNING)
            && let CompileError::Features(list) = &mut error
        {
            list.push(request_note(format!(
                "the GPOS table does not fit its offsets: set the parameter {} to write the kerning lookups as extension lookups",
                crate::kern_ext::USE_EXTENSION_KERNING
            )));
        }
        error
    })?;
    if opts.gpos
        && flag(resolved, crate::kern_ext::USE_EXTENSION_KERNING)
        && let Some(bytes) = compiled.gpos.as_deref().and_then(crate::kern_ext::extend)
    {
        compiled.gpos = Some(bytes);
    }
    let diagnostics: Vec<EntryDiagnostic> = map.map_all(compiled.warnings.clone());
    warnings.extend(diagnostics.iter().map(|d| describe(&entries, d)));
    warnings.extend(rules_left_out(&entries, map, &compiled.left_out));
    let declared = first.features.iter().map(|(tag, _)| *tag).collect();
    let debg = compiled.lookup_debug.as_ref().map(|debug| {
        // The entries' files exist only during the compile: their lookups are placed in the
        // assembled code, under the root file's name.
        let lines = ExpandedLines::new(request.files);
        let mut debug = debug.clone();
        for place in debug.gsub.iter_mut().chain(&mut debug.gpos).filter_map(|o| o.place.as_mut()) {
            if let Some(line) = lines.line(&place.file, place.line) {
                place.line = line;
                place.file = request.files.root().to_string();
            }
        }
        debug.to_debg(&|file: &str| file.to_string())
    });
    let inputs = live_inputs(generated_lookups);
    Ok(LayoutTables { compiled, diagnostics, declared, debg, code, inputs })
}
