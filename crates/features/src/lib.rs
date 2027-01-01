//! GlyphCraft features (L2): the generated pair kerning a compiled font gets, as a `GPOS` table,
//! the mark writer ([`marks`], M6.17), and feature code made ready for the compiler (M8).
//!
//! Feature code, for one [`Target`] (`docs/plans/M8.md` § 3, `docs/spec/12-feature-code.md` § 1):
//!
//! | Step | Module | Package |
//! |---|---|---|
//! | Automatic entries regenerated, Update and Update Entry | [`auto`] (generators in its submodules) | M8.9–M8.13 |
//! | Instance parameters applied to the entries | [`params`] | M8.3 |
//! | Tokens expanded against the target's values | [`tokens`], [`tokens_predicate`], [`target`] | M8.5, M8.6 |
//! | Syntax extensions and `#ifdef VARIABLE` lowered | [`lower`] | M8.4 |
//! | The variable syntax lowered (variable target) | [`variable`] | M9.11 |
//! | Entries assembled into virtual files with a source map | [`assemble`], [`source_map`] | M8.3 |
//! | Implicit features in neutral form | [`implicit`] | M8.7 |
//! | The glyphs the font is made without told to the compiler, whose tables lose them, and rules taken out of the source with a glyph | [`left_out`] | R21 |
//! | Compiling | `glyphcraft_fea::compile` | M8.2 |
//!
//! Beside the pipeline: editor helpers ([`edit`], M8.15), renames followed into the code
//! ([`rename`]), snippets ([`snippets`], M8.16) and the
//! registered feature tags ([`registry`], M8.14). Every pass reads untrusted code within
//! [`MAX_ENTRY_BYTES`] per entry and [`MAX_ENTRIES`] entries, and reports problems as
//! diagnostics with byte spans, never a panic.
//!
//! The pair kerning:
//!
//! [`kern_feature`] writes one master's kerning (`compile.kernValueLookup`,
//! `compile.kernFeatureWriter`, `kerning.implicitKernFeature`, `autoFeature.kern`,
//! `autoFeature.dist`) as fontc's kern writer does, which follows ufo2ft's:
//!
//! 1. The master's stored pairs (those of the master it follows when its metrics are linked),
//!    left-to-right and right-to-left in one table in logical order (`resolve`).
//! 2. Every rule resolved to the value that applies to it: the pair, then each glyph side as
//!    itself and as its group, then 0. A glyph–group pair becomes one glyph pair per member; a
//!    group–group pair of 0 is left out; a zero exception stays. Values are rounded half up.
//! 3. Rules split by the scripts of their glyphs (from `cmap` and the Unicode Script_Extensions)
//!    into one lookup per group of scripts, rules with marks in lookups of their own; a rule
//!    whose glyphs mix strong directions is left out; right-to-left rules also move the glyph
//!    (`kern`).
//! 4. Each lookup goes to the `kern` feature of its scripts, or to `dist` for the Indic and
//!    Universal Shaping Engine scripts, Khmer and Myanmar; the default script gets the common
//!    lookups and those of the left-to-right scripts. Glyph pairs come before class pairs in
//!    each lookup; offsets that overflow are resolved when write-fonts writes the table
//!    (`gpos`).
//!
//! The source's feature-writer setting ([`kern_tags`]) can turn `kern` or `dist` off.
//!
//! 6. Vertical kerning becomes one `vkrn` lookup, in the default script, every script that has
//!    generated kerning, and the code's language systems of the scripts of the kerned glyphs. The
//!    reference compilers write none; the reference app does.
//!
//! [`evaluate::PairEvaluator`] reads the pair kerning of a compiled font back, for tests and the
//! oracle comparison.
//!
//! Every count the work grows with is capped ([`KernLimits`]): the rules, the glyph pairs handed
//! to the table builder, the classes of a lookup, the class-table cells, the groups of scripts,
//! and the work as a whole. Each cap is checked before the work it bounds. The class-table cells
//! are counted from the builder's subtables once a lookup's rules are in, before the build
//! allocates the tables; the rules themselves are bounded by the rule and glyph-pair caps.
#![forbid(unsafe_code)]

pub mod assemble;
pub mod auto;
pub mod code_edit;
pub mod edit;
pub mod evaluate;
pub mod fea_variable;
pub mod glyph_refs;
mod gpos;
pub mod implicit;
mod kern;
mod kern_context;
pub mod large;
pub mod left_out;
pub mod lower;
pub mod marks;
pub mod optical;
pub mod params;
pub mod per_master;
mod properties;
pub mod registry;
pub mod rename;
mod resolve;
pub mod rules;
pub mod snippets;
pub mod source_map;
pub mod target;
pub mod tokens;
pub mod tokens_predicate;
pub mod turns;
mod unicode18;
pub mod var_info;
pub mod var_layout;
pub mod variable;
pub mod variant_names;
mod writers;

use std::collections::{BTreeSet, HashMap};

pub use assemble::{Assembly, assemble};
use glyphcraft_model::Font;
use glyphcraft_spacing::kerning::KernIndex;
pub use kern::KernScripts;
pub use kern_context::named as named_contexts;
pub use properties::{is_right_to_left, is_right_to_left_script};
use resolve::KernPair;
pub use source_map::{EntryDiagnostic, EntryKind, EntryRange, EntryRef, OffsetMap, SourceMap, stored_place};
pub use target::{AnchorMap, AnchorSource, GlyphMetric, MasterValues, Target, TargetValues};
use write_fonts::tables::gpos::Gpos;
use write_fonts::types::{GlyphId16, Tag};
pub use writers::{FEATURE_WRITERS_KEY, KernTags, MAX_QUANTIZATION, append_tags, kern_tags, unknown_writers};

/// Most bytes of code one prefix, class or feature may hold.
pub const MAX_ENTRY_BYTES: usize = 4 << 20;
/// Most prefixes, classes and features one font may hold together (the UFO feature splitter's
/// cap).
pub const MAX_ENTRIES: usize = 100_000;

/// Most rules the kerning of one master may resolve to, glyph–group pairs expanded to their
/// members.
pub const MAX_KERN_RULES: usize = 2_000_000;
/// Most glyph pairs the lookups of one master may hold, group–glyph rules expanded to their
/// members. The table builder keeps about 400 bytes for each, so the cap bounds it at about
/// 200 MB; the largest corpus font, Inter, has 11,442.
pub const MAX_GLYPH_PAIRS: usize = 500_000;
/// Most cells of the class tables of one lookup: in each class subtable, first classes times
/// second classes plus one. The built table holds a 112-byte record for every cell.
pub const MAX_CLASS_CELLS: usize = 1_000_000;
/// Most class-table cells of all the lookups of one master together: about 220 MB of records.
/// Inter, the largest corpus font, has 25,317.
pub const MAX_TOTAL_CLASS_CELLS: usize = 2_000_000;
/// Most first classes, and most second classes, of one lookup: a class definition numbers its
/// classes with 16 bits, class 0 included.
pub const MAX_CLASSES_PER_LOOKUP: usize = 65_534;
/// Most groups of scripts the rules may fall into before they are merged.
pub const MAX_SCRIPT_SETS: usize = 1_000;
/// Most steps (pairs read, group members visited or copied, rules added, class cells) the
/// writer may take for one master.
pub const MAX_KERN_WORK: usize = 100_000_000;

/// The caps [`kern_feature`] works under. The default is the `MAX_…` constants; smaller caps
/// are for tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KernLimits {
    pub rules: usize,
    pub glyph_pairs: usize,
    pub class_cells: usize,
    pub total_class_cells: usize,
    pub classes_per_lookup: usize,
    pub script_sets: usize,
    pub work: usize,
}

impl Default for KernLimits {
    fn default() -> Self {
        Self {
            rules: MAX_KERN_RULES,
            glyph_pairs: MAX_GLYPH_PAIRS,
            class_cells: MAX_CLASS_CELLS,
            total_class_cells: MAX_TOTAL_CLASS_CELLS,
            classes_per_lookup: MAX_CLASSES_PER_LOOKUP,
            script_sets: MAX_SCRIPT_SETS,
            work: MAX_KERN_WORK,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum FeatureError {
    #[error("the kerning has more than {limit} {what}")]
    TooMany { what: &'static str, limit: usize },
    #[error("the kerning cannot be written: {0}")]
    Kerning(String),
    /// A count or size of the feature code beyond its cap.
    #[error("the feature code has more than {limit} {what}")]
    Limit { what: &'static str, limit: usize },
    /// The code has errors, mapped to the entries that hold them; never empty.
    #[error("{}", source_map::summary(.0))]
    Code(Vec<EntryDiagnostic>),
    /// A target or request this build cannot serve yet (an instance, the variable font).
    #[error("{0}")]
    Unsupported(String),
    /// A function whose M9 package has not been written yet.
    #[error("{0} is not available yet")]
    NotYetImplemented(&'static str),
}

/// A mark glyph: one with an advance (spacing) or without.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkSpacing {
    Spacing,
    NonSpacing,
}

/// One glyph of the compiled font, at its glyph id.
#[derive(Clone, Copy, Debug)]
pub struct KernGlyph<'a> {
    pub name: &'a str,
    pub codepoints: &'a [u32],
    /// `Some` for a glyph of the mark class.
    pub mark: Option<MarkSpacing>,
}

/// What [`kern_feature`] writes from.
pub struct KernRequest<'a> {
    pub font: &'a Font,
    /// The font's kerning index ([`KernIndex::new`]).
    pub index: &'a KernIndex,
    /// The master compiled.
    pub master: &'a str,
    /// The glyphs in the compiled font's order: a glyph's index is its glyph id.
    pub glyphs: &'a [KernGlyph<'a>],
    /// The features the source's feature-writer setting asks for ([`kern_tags`]).
    pub tags: KernTags,
    pub limits: KernLimits,
    /// The feature code's language systems, as (script, language) in code order
    /// ([`glyphcraft_fea::FirstPass::language_systems`]); empty without feature code.
    pub language_systems: &'a [(Tag, Tag)],
    /// The feature code's `GSUB` alone ([`glyphcraft_fea::FirstPass::gsub`]): unencoded glyphs it
    /// reaches take the scripts and directions of the glyphs they come from.
    pub gsub: Option<&'a [u8]>,
    /// The variable font's masters, `master` (the origin) first: every master's pairs are
    /// written, each value as the origin's plus deltas. `None` for a static font.
    pub variable: Option<&'a var_layout::VarLayout>,
    /// The glyphs made of alternate layers, which can stand in the place of their parent in the text of a variable
    /// font. The pairs of `font` name them; its kerning contexts name the parent alone.
    pub alternates: Option<&'a Alternates>,
}

/// A glyph with alternate layers → the glyphs made of them.
pub type Alternates = HashMap<String, Vec<String>>;

/// The generated kerning.
#[derive(Debug)]
pub struct KernFeature {
    /// `None` when there is no kerning to write.
    pub gpos: Option<Gpos>,
    /// How many lookups the table has.
    pub lookups: usize,
    /// What the user should know: left-out rules, values that did not fit.
    pub warnings: Vec<String>,
}

/// What the writer may still do ([`KernLimits::work`]).
pub(crate) struct Budget {
    left: usize,
    limit: usize,
}

impl Budget {
    pub(crate) fn new(limit: usize) -> Self {
        Self { left: limit, limit }
    }

    pub(crate) fn spend(&mut self, n: usize) -> Result<(), FeatureError> {
        self.left = self.left.checked_sub(n).ok_or(FeatureError::TooMany { what: "steps of work", limit: self.limit })?;
        Ok(())
    }

    /// Spends one step for each glyph of a side.
    pub(crate) fn spend_glyphs(&mut self, n: u64) -> Result<(), FeatureError> {
        self.spend(usize::try_from(n).unwrap_or(usize::MAX))
    }
}

/// The `GPOS` table of `req.master`'s kerning, without the contextual kerning: only the feature compiler writes that
/// ([`kern_lookups`]).
pub fn kern_feature(req: &KernRequest) -> Result<KernFeature, FeatureError> {
    if req.variable.is_some() {
        return Err(FeatureError::Unsupported("variable kerning goes through the feature compiler, which writes the variation store".into()));
    }
    let (kerns, _, warnings) = kern_rules(req)?;
    let lookups = kerns.lookups.len();
    let gpos = gpos::build(kerns)?;
    Ok(KernFeature { lookups: if gpos.is_some() { lookups } else { 0 }, gpos, warnings })
}

/// `req.master`'s kerning in the feature compiler's neutral form, with the warnings: each lookup
/// that skips marks gets a mark filtering set of the spacing marks when the font has any, as
/// fontc writes it beside a `GDEF` table.
pub fn kern_lookups(req: &KernRequest) -> Result<(glyphcraft_fea::GeneratedLookups, Vec<String>), FeatureError> {
    kern_lookups_by_script(req).map(|(lookups, warnings, _)| (lookups, warnings))
}

/// [`kern_lookups`]' result with how the kerning was split.
pub type KernLookups = (glyphcraft_fea::GeneratedLookups, Vec<String>, Option<KernScripts>);

/// [`kern_lookups`] with how the kerning was split into lookups; `None` without kerning, with contextual kerning, whose
/// rules read every pair of their glyphs, and with Keep Kerning in one Lookup, which joins them again.
pub fn kern_lookups_by_script(req: &KernRequest) -> Result<KernLookups, FeatureError> {
    let (mut kerns, contexts, warnings) = kern_rules(req)?;
    let scripts = kerns.scripts.take().filter(|_| !req.tags.one_lookup && contexts.iter().all(Vec::is_empty));
    let mut spacing_marks: Vec<GlyphId16> = req
        .glyphs
        .iter()
        .enumerate()
        .filter(|(_, g)| g.mark == Some(MarkSpacing::Spacing))
        .filter_map(|(i, _)| u16::try_from(i).ok().map(GlyphId16::new))
        .collect();
    spacing_marks.sort_unstable();
    let mut out = glyphcraft_fea::GeneratedLookups { axes: req.variable.map(|v| v.axes().to_vec()).unwrap_or_default(), ..Default::default() };
    let skipping = |ignore_marks: bool| match (ignore_marks, spacing_marks.is_empty()) {
        (true, true) => (glyphcraft_fea::LookupFlags::IGNORE_MARKS, None),
        (true, false) => (0, Some(spacing_marks.clone())),
        (false, _) => (0, None),
    };
    for lookup in kerns.lookups {
        let (flags, filter_set) = skipping(lookup.ignore_marks);
        out.lookups.push(glyphcraft_fea::GeneratedLookup {
            class: String::new(),
            flags: glyphcraft_fea::LookupFlags(flags),
            filter_set,
            rules: glyphcraft_fea::GeneratedRules::Pair { glyph_pairs: lookup.glyph_pairs, class_pairs: lookup.class_pairs },
            joined: false,
        });
    }
    for (key, indices) in kerns.features {
        out.features.insert(glyphcraft_fea::FeatureKey { feature: key.feature, script: key.script, language: key.language }, indices);
    }
    for (contexts, keys) in contexts.into_iter().zip(kerns.context_keys).filter(|(contexts, _)| !contexts.is_empty()) {
        let (flags, filter_set) = skipping(req.tags.ignore_marks);
        for key in keys {
            let key = glyphcraft_fea::FeatureKey { feature: key.feature, script: key.script, language: key.language };
            out.features.entry(key).or_default().push(out.lookups.len());
        }
        out.lookups.push(glyphcraft_fea::GeneratedLookup {
            class: String::new(),
            flags: glyphcraft_fea::LookupFlags(flags),
            filter_set,
            rules: glyphcraft_fea::GeneratedRules::Context { rules: contexts },
            joined: false,
        });
    }
    if req.tags.one_lookup {
        merge_kern_lookups(&mut out);
    }
    Ok((out, warnings, scripts))
}

/// The kerning rules among a few glyphs of a font whose kerning was split into lookups as `scripts` says:
/// `req.glyphs` are those glyphs, `ids` their glyph ids, in rising order. Each list of rules comes with the
/// index of its lookup in [`kern_lookups`]' result for the whole font. `None` when the font's lookups have
/// no room for a rule, so the font has to be written again.
pub fn kern_lookups_among(
    req: &KernRequest,
    ids: &[GlyphId16],
    scripts: &KernScripts,
) -> Result<Option<Vec<(usize, glyphcraft_fea::GeneratedRules)>>, FeatureError> {
    let mut budget = Budget::new(req.limits.work);
    let mut quiet = Vec::new();
    let (pairs, vertical) = sorted_pairs(req, &mut budget, &mut quiet)?;
    let marks = req.glyphs.iter().zip(0u16..).filter_map(|(g, i)| Some((GlyphId16::new(i), g.mark?))).collect();
    scripts.among(ids, &pairs, &vertical, marks, req.tags, &req.limits, &mut budget)
}

/// Keep Kerning in one Lookup: the pair lookups with the same flags and filtering set become one
/// lookup (the first of each kind keeps its place), so a shaper that reads only the first kerning
/// lookup finds every pair. Base pairs and mark pairs differ in their flags and stay two lookups.
/// Where two merged lookups hold a rule for the same pair, the earlier one wins.
fn merge_kern_lookups(out: &mut glyphcraft_fea::GeneratedLookups) {
    use glyphcraft_fea::GeneratedRules;
    // The vertical kerning (`vkrn`) holds vertical values and stays apart.
    let vertical: std::collections::HashSet<usize> =
        out.features.iter().filter(|(key, _)| key.feature.to_be_bytes() == *b"vkrn").flat_map(|(_, indices)| indices.iter().copied()).collect();
    let old = std::mem::take(&mut out.lookups);
    let mut remap = Vec::with_capacity(old.len());
    let mut kept_from: Vec<bool> = Vec::new();
    for (index, lookup) in old.into_iter().enumerate() {
        let mergeable = !vertical.contains(&index);
        let same = if mergeable {
            out.lookups.iter().zip(&kept_from).position(|(kept, &m)| {
                m && kept.flags == lookup.flags && kept.filter_set == lookup.filter_set && matches!(kept.rules, GeneratedRules::Pair { .. })
            })
        } else {
            None
        };
        match (same, lookup.rules) {
            (Some(at), GeneratedRules::Pair { glyph_pairs, class_pairs }) => {
                if let Some(GeneratedRules::Pair { glyph_pairs: g, class_pairs: c }) = out.lookups.get_mut(at).map(|l| &mut l.rules) {
                    g.extend(glyph_pairs);
                    c.extend(class_pairs);
                }
                remap.push(at);
            }
            (_, rules) => {
                remap.push(out.lookups.len());
                kept_from.push(mergeable);
                out.lookups.push(glyphcraft_fea::GeneratedLookup { rules, ..lookup });
            }
        }
    }
    for indices in out.features.values_mut() {
        let mut seen = std::collections::HashSet::new();
        *indices = indices.iter().filter_map(|i| remap.get(*i).copied()).filter(|i| seen.insert(*i)).collect();
    }
}

/// The script tags, but the default one, that the kern writer registers features for in an export of any
/// master of `req.font`; `req.master` is not read. The writer itself runs, on the pairs of all masters, as
/// for a variable font.
pub(crate) fn kerned_script_tags(req: &KernRequest) -> Result<BTreeSet<Tag>, FeatureError> {
    let mut budget = Budget::new(req.limits.work);
    let mut quiet = Vec::new();
    let (mut pairs, mut vertical, mut contextual) = (Vec::new(), Vec::new(), [Vec::new(), Vec::new()]);
    for master in req.font.masters.iter() {
        let request = KernRequest { master: &master.id, ..*req };
        let (across, down) = sorted_pairs(&request, &mut budget, &mut quiet)?;
        for (all, contexts) in contextual.iter_mut().zip(kern_context::contexts(&request, &across, &mut quiet)?) {
            all.extend(contexts.pairs);
        }
        pairs.extend(across);
        vertical.extend(down);
    }
    for list in [&mut pairs, &mut vertical] {
        list.sort();
        // One pair for the same sides, and not a zero where another master has a value: the writer drops
        // class pairs of zero.
        list.dedup_by(|next, kept| next.side1 == kept.side1 && next.side2 == kept.side2 && (next.value.is_all_zeros() || !kept.value.is_all_zeros()));
    }
    let kerns = write_rules(req, &pairs, &vertical, &contextual, &mut budget, &mut quiet)?;
    Ok(kerns
        .features
        .keys()
        .chain(kerns.context_keys.iter().flatten())
        .map(|key| key.script)
        .filter(|script| *script != properties::DFLT_SCRIPT)
        .collect())
}

/// The kern writer's lookups and features and the contextual rules of left-to-right and of right-to-left text, with the
/// warnings.
fn kern_rules(req: &KernRequest) -> Result<(kern::Kerns, [Vec<glyphcraft_fea::ContextRule>; 2], Vec<String>), FeatureError> {
    let mut budget = Budget::new(req.limits.work);
    let mut warnings = Vec::new();
    let (pairs, vertical) = sorted_pairs(req, &mut budget, &mut warnings)?;
    let contexts = kern_context::contexts(req, &pairs, &mut warnings)?;
    let [mut ltr, mut rtl] = contexts;
    let contextual = [std::mem::take(&mut ltr.pairs), std::mem::take(&mut rtl.pairs)];
    let kerns = write_rules(req, &pairs, &vertical, &contextual, &mut budget, &mut warnings)?;
    let [ltr_keys, rtl_keys] = &kerns.context_keys;
    let rules = [(ltr.rules, ltr_keys), (rtl.rules, rtl_keys)].map(|(rules, keys)| if keys.is_empty() { Vec::new() } else { rules });
    Ok((kerns, rules, warnings))
}

/// The horizontal and the vertical rules `req` asks for, each list sorted.
fn sorted_pairs(req: &KernRequest, budget: &mut Budget, warnings: &mut Vec<String>) -> Result<(Vec<KernPair>, Vec<KernPair>), FeatureError> {
    let horizontal = req.tags.kern || req.tags.dist;
    let mut pairs = if horizontal { resolve::kern_pairs(req, false, budget, warnings)? } else { Vec::new() };
    let mut vertical = if req.tags.vkrn { resolve::kern_pairs(req, true, budget, warnings)? } else { Vec::new() };
    pairs.sort();
    vertical.sort();
    Ok((pairs, vertical))
}

/// The lookups and features of `pairs` and `vertical`, sorted rules of `req`'s glyphs, and the features of the
/// `contextual` pairs.
fn write_rules(
    req: &KernRequest,
    pairs: &[KernPair],
    vertical: &[KernPair],
    contextual: &[Vec<KernPair>; 2],
    budget: &mut Budget,
    warnings: &mut Vec<String>,
) -> Result<kern::Kerns, FeatureError> {
    if pairs.is_empty() && vertical.is_empty() && contextual.iter().all(Vec::is_empty) {
        return Ok(kern::Kerns::default());
    }
    let mut char_map: HashMap<u32, GlyphId16> = HashMap::new();
    let mut marks: HashMap<GlyphId16, MarkSpacing> = HashMap::new();
    for (i, g) in req.glyphs.iter().enumerate() {
        let Ok(id) = u16::try_from(i) else { break };
        let gid = GlyphId16::new(id);
        for cp in g.codepoints {
            char_map.entry(*cp).or_insert(gid);
        }
        if let Some(spacing) = g.mark {
            marks.insert(gid, spacing);
        }
    }

    let code = kern::KernCode::new(req.language_systems, req.gsub);
    let mut skipped = kern::Skipped::default();
    let axes = req.variable.map(|v| v.axes().to_vec()).unwrap_or_default();
    let kerns = kern::finalize_kerning(pairs, vertical, contextual, &code, &char_map, marks, req.tags, &req.limits, budget, &mut skipped, &axes)?;
    if skipped.ambiguous_direction > 0 {
        warnings.push(format!(
            "{} kerning {rules} mix left-to-right and right-to-left characters",
            skipped.ambiguous_direction,
            rules = glyphcraft_model::noun(skipped.ambiguous_direction, "rule was left out: its glyphs", "rules were left out: their glyphs")
        ));
    }
    if skipped.mixed_direction > 0 {
        warnings.push(format!(
            "{} {parts} belong to scripts of opposite directions",
            skipped.mixed_direction,
            parts = glyphcraft_model::noun(
                skipped.mixed_direction,
                "part of a kerning rule was left out: its sides",
                "parts of kerning rules were left out: their sides"
            )
        ));
    }
    Ok(kerns)
}

#[cfg(test)]
mod tests;
