//! Generated contextual adjustments ([`GeneratedRules::Context`]): a chaining lookup with a subtable for each rule, and
//! the single adjustment lookups its rules apply.
//!
//! fea-rs's feature writer interface takes neither kind. The provider hands it pair lookups in their place, so that
//! fea-rs places them, numbers them and adds the deltas of their values to the font's variation store: one for each
//! single adjustment lookup, whose values stand in pairs with glyph 0, and one for the chaining lookup, with a pair that
//! means nothing. All are claimed for a script of our own ([`CLAIM_SCRIPT`]), which tells their places in the finished
//! table; there [`finish`] puts the real lookups and takes the claim out, as for `vkrn` ([`crate::provider`]).
//!
//! A rule adjusts one glyph and reads the rest of its context behind it, so the next glyph can be adjusted by a rule of
//! its own.

use std::collections::BTreeMap;

use fea_rs::GlyphSet;
use fea_rs::compile::{FeatureBuilder, LookupId, PendingLookup};
use write_fonts_052::tables::gpos::builders::{PairPosBuilder, ValueRecordBuilder};
use write_fonts_052::tables::gpos::{Gpos, PairPos, PositionChainContext, PositionLookup, SinglePos, SinglePosFormat2};
use write_fonts_052::tables::layout::{
    ChainedSequenceContext, ChainedSequenceContextFormat3, CoverageTable, Lookup, LookupFlag, SequenceLookupRecord,
};

use crate::generated::ContextRule;
use crate::provider::{drop_unreferenced, for_lang_systems};
use crate::{GeneratedLookups, GeneratedRules, GlyphId16, Tag, Value};

/// The script the lookups are claimed for until the table is finished.
pub(crate) const CLAIM_SCRIPT: Tag = Tag::new(b"~fx~");

/// How many of the last single adjustment lookups are tried for the values of another rule before it gets its own.
const TRIED: usize = 64;

/// The single adjustment lookups of some rules, and for each rule the one it applies.
#[derive(Default)]
struct Plan<'a> {
    singles: Vec<BTreeMap<GlyphId16, &'a Value>>,
    of: Vec<Option<usize>>,
}

/// Rules share a lookup unless they give one glyph two values.
fn plan(rules: &[ContextRule]) -> Plan<'_> {
    let mut plan = Plan::default();
    for rule in rules {
        let Some(value) = rule.value.as_ref().filter(|_| !rule.glyphs.is_empty()) else {
            plan.of.push(None);
            continue;
        };
        let fits = |single: &BTreeMap<GlyphId16, &Value>| rule.glyphs.iter().all(|g| single.get(g).is_none_or(|held| *held == value));
        let from = plan.singles.len().saturating_sub(TRIED);
        let at = plan.singles.iter().skip(from).position(fits).map_or(plan.singles.len(), |i| from + i);
        if at == plan.singles.len() {
            plan.singles.push(BTreeMap::new());
        }
        if let Some(single) = plan.singles.get_mut(at) {
            single.extend(rule.glyphs.iter().map(|g| (*g, value)));
        }
        plan.of.push(Some(at));
    }
    plan
}

/// Adds the stand-ins for the lookups of `rules` and returns their ids, the chaining lookup's last; none without rules.
pub(crate) fn add(
    builder: &mut FeatureBuilder,
    rules: &[ContextRule],
    flags: LookupFlag,
    filter: Option<&GlyphSet>,
    value: &dyn Fn(&Value) -> ValueRecordBuilder,
) -> Vec<LookupId> {
    if rules.is_empty() {
        return Vec::new();
    }
    let nothing = GlyphId16::new(0);
    let mut add = |pairs: PairPosBuilder| builder.add_lookup(PendingLookup::new(vec![pairs], flags, filter.cloned()));
    let mut ids: Vec<LookupId> = plan(rules)
        .singles
        .iter()
        .map(|single| {
            let mut pairs = PairPosBuilder::default();
            for (glyph, v) in single {
                pairs.insert_pair(*glyph, value(v), nothing, ValueRecordBuilder::new());
            }
            add(pairs)
        })
        .collect();
    let mut chain = PairPosBuilder::default();
    chain.insert_pair(nothing, ValueRecordBuilder::new().with_x_advance(1), nothing, ValueRecordBuilder::new());
    ids.push(add(chain));
    ids
}

/// Whether `generated` has lookups claimed for [`CLAIM_SCRIPT`].
pub(crate) fn has_claim(generated: &GeneratedLookups) -> bool {
    generated.lookups.iter().any(|l| matches!(&l.rules, GeneratedRules::Context { rules } if !rules.is_empty()))
}

/// Puts the lookups of `generated`'s contextual rules in the place of their stand-ins, and takes the claim out of `gpos`.
pub(crate) fn finish(gpos: &mut Gpos, generated: &GeneratedLookups) -> Result<(), String> {
    let misplaced = || "the generated contextual kerning lookups were not found".to_string();
    let scripts = &mut gpos.script_list.script_records;
    let at = scripts.iter().position(|r| r.script_tag == CLAIM_SCRIPT).ok_or_else(misplaced)?;
    let mut claimed = std::collections::BTreeSet::new();
    for_lang_systems(&mut scripts.remove(at).script, |lang| claimed.extend(lang.feature_indices.iter().copied()));
    let features = &gpos.feature_list.feature_records;
    // fea-rs keeps the order the lookups were added in.
    let lookups: std::collections::BTreeSet<u16> =
        claimed.iter().filter_map(|i| features.get(usize::from(*i))).flat_map(|r| r.feature.lookup_list_indices.iter().copied()).collect();
    let mut places = lookups.into_iter();
    for rules in generated.lookups.iter().filter_map(|l| if let GeneratedRules::Context { rules } = &l.rules { Some(rules) } else { None }) {
        if rules.is_empty() {
            continue;
        }
        let plan = plan(rules);
        let singles: Vec<u16> = places.by_ref().take(plan.singles.len()).collect();
        let chain = places.next().filter(|_| singles.len() == plan.singles.len()).ok_or_else(misplaced)?;
        for index in &singles {
            replace(gpos, *index, single).ok_or_else(misplaced)?;
        }
        replace(gpos, chain, |stand_in| {
            let subtables = rules.iter().zip(&plan.of).map(|(rule, single)| subtable(rule, single.and_then(|s| singles.get(s).copied()))).collect();
            Some(PositionLookup::ChainContextual(with_flags(stand_in, subtables)))
        })
        .ok_or_else(misplaced)?;
    }
    drop_unreferenced(gpos, claimed);
    Ok(())
}

type Pairs = Lookup<PairPos>;

/// Replaces the pair lookup `index` by what `make` makes of it.
fn replace(gpos: &mut Gpos, index: u16, make: impl FnOnce(&Pairs) -> Option<PositionLookup>) -> Option<()> {
    let slot = gpos.lookup_list.lookups.get_mut(usize::from(index))?;
    let made = match &**slot {
        PositionLookup::Pair(pairs) => make(pairs)?,
        _ => return None,
    };
    slot.set(made);
    Some(())
}

/// A lookup of `subtables` with the flags and the mark filtering set of `stand_in`.
fn with_flags<T: Default>(stand_in: &Pairs, subtables: Vec<T>) -> Lookup<T> {
    let mut lookup = Lookup::new(stand_in.lookup_flag, subtables);
    lookup.mark_filtering_set = stand_in.mark_filtering_set;
    lookup
}

/// The single adjustments whose values the pairs hold.
fn single(pairs: &Pairs) -> Option<PositionLookup> {
    let mut subtables = Vec::with_capacity(pairs.subtables.len());
    for subtable in &pairs.subtables {
        let PairPos::Format1(table) = &**subtable else { return None };
        let values = table.pair_sets.iter().map(|set| set.pair_value_records.first().map(|r| r.value_record1.clone())).collect::<Option<Vec<_>>>()?;
        subtables.push(SinglePos::Format2(SinglePosFormat2::new((*table.coverage).clone(), values)));
    }
    Some(PositionLookup::Single(with_flags(pairs, subtables)))
}

fn subtable(rule: &ContextRule, single: Option<u16>) -> PositionChainContext {
    let coverage = |set: &Vec<GlyphId16>| {
        let mut glyphs = set.clone();
        glyphs.sort_unstable();
        glyphs.dedup();
        glyphs.into_iter().collect::<CoverageTable>()
    };
    // The glyphs before are listed from the adjusted one outwards.
    let before = rule.before.iter().rev().map(coverage).collect();
    let records = single.map(|index| SequenceLookupRecord::new(0, index)).into_iter().collect();
    ChainedSequenceContext::Format3(ChainedSequenceContextFormat3::new(
        before,
        vec![coverage(&rule.glyphs)],
        rule.after.iter().map(coverage).collect(),
        records,
    ))
    .into()
}
