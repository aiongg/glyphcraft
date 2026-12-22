//! A static font's features where the code has `variation` blocks (P12.layout.1; rows
//! `fea.var.conditionset`, `fea.var.variation`, `fea.var.variationNull`).
//!
//! fea-rs compiles the blocks as for the variable font, into a feature variations table. A
//! shaper takes the first of its records whose conditions hold at the font's location and uses
//! the lookups that record gives each feature it names. [`settle_gsub`] and [`settle_gpos`] do
//! that once, for the static font's location, and take the table out. The lookups of the blocks
//! that do not apply stay in the lookup list, where no feature uses them.

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use write_fonts_052::tables::gpos::Gpos;
use write_fonts_052::tables::gsub::Gsub;
use write_fonts_052::tables::layout::{Condition, ConditionSet, FeatureList, FeatureVariations, ScriptList};
use write_fonts_052::types::F2Dot14;

use crate::Tag;

/// `table` without feature variations, its features as they are at `at` (a normalised coordinate
/// per axis); `None` when no feature is left.
pub(crate) fn settle_gsub(table: &mut Option<Gsub>, at: &[F2Dot14]) {
    let Some(gsub) = table.as_mut() else { return };
    let Some(variations) = std::mem::take(&mut gsub.feature_variations).into_inner() else { return };
    if !settle(&mut gsub.feature_list, &mut gsub.script_list, &variations, at) {
        *table = None;
    }
}

/// [`settle_gsub`] for `GPOS`.
pub(crate) fn settle_gpos(table: &mut Option<Gpos>, at: &[F2Dot14]) {
    let Some(gpos) = table.as_mut() else { return };
    let Some(variations) = std::mem::take(&mut gpos.feature_variations).into_inner() else { return };
    if !settle(&mut gpos.feature_list, &mut gpos.script_list, &variations, at) {
        *table = None;
    }
}

/// Gives the features their lookups at `at`, and takes out those `variations` names that have
/// none there. Whether a feature is left.
fn settle(features: &mut FeatureList, scripts: &mut ScriptList, variations: &FeatureVariations, at: &[F2Dot14]) -> bool {
    let records = &variations.feature_variation_records;
    let named: BTreeSet<u16> = records
        .iter()
        .filter_map(|r| r.feature_table_substitution.as_ref())
        .flat_map(|table| table.substitutions.iter().map(|s| s.feature_index))
        .collect();
    let applied = records.iter().find(|r| holds(r.condition_set.as_ref(), at)).and_then(|r| r.feature_table_substitution.as_ref());
    for substitution in applied.into_iter().flat_map(|table| &table.substitutions) {
        if let Some(record) = features.feature_records.get_mut(usize::from(substitution.feature_index)) {
            record.feature.lookup_list_indices = substitution.alternate_feature.lookup_list_indices.clone();
        }
    }
    let empty = |i: &u16| {
        let record = features.feature_records.get(usize::from(*i));
        record.is_some_and(|r| r.feature.lookup_list_indices.is_empty() && r.feature.feature_params.as_ref().is_none())
    };
    let dropped: BTreeSet<u16> = named.into_iter().filter(empty).collect();
    crate::provider::remove_features(features, scripts, &dropped);
    share(features, scripts);
    !features.feature_records.is_empty()
}

/// Makes one record of those of a feature that have the same lookups now that the conditions are gone,
/// as code without conditions has it.
fn share(features: &mut FeatureList, scripts: &mut ScriptList) {
    let mut again: BTreeMap<u16, u16> = BTreeMap::new();
    {
        let mut first: HashMap<(Tag, &[u16]), u16> = HashMap::new();
        for (index, record) in features.feature_records.iter().enumerate() {
            let Ok(index) = u16::try_from(index) else { break };
            match first.entry((record.feature_tag, record.feature.lookup_list_indices.as_slice())) {
                Entry::Occupied(known) => {
                    again.insert(index, *known.get());
                }
                Entry::Vacant(entry) => {
                    entry.insert(index);
                }
            }
        }
    }
    let shared = |index: &mut u16| {
        if let Some(known) = again.get(index) {
            *index = *known;
        }
    };
    for record in &mut scripts.script_records {
        crate::provider::for_lang_systems(&mut record.script, |system| {
            shared(&mut system.required_feature_index);
            system.feature_indices.iter_mut().for_each(shared);
        });
    }
    crate::provider::remove_features(features, scripts, &again.keys().copied().collect());
}

/// Whether every condition of `set` holds at `at`; a record without conditions always applies.
fn holds(set: Option<&ConditionSet>, at: &[F2Dot14]) -> bool {
    set.is_none_or(|set| {
        set.conditions.iter().all(|condition| match &**condition {
            Condition::Format1AxisRange(range) => {
                let v = at.get(usize::from(range.axis_index)).copied().unwrap_or(F2Dot14::ZERO);
                range.filter_range_min_value <= v && v <= range.filter_range_max_value
            }
            // fea-rs writes no other format.
            _ => false,
        })
    })
}
