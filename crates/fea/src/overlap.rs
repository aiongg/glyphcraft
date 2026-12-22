//! Feature variation records whose conditions overlap, made into records of which the first that
//! holds has the lookups of all that hold: a shaper applies one record only, and fea-rs makes a record
//! of each condition set, with the features of that set alone.
//!
//! The rows' regions are every intersection of the records' boxes, those in more boxes first. A record
//! lists a feature's whole lookups under its conditions, so the lookups of two records of one feature
//! are joined too.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use write_fonts_052::tables::layout::{
    Condition, ConditionFormat1, ConditionSet, Feature, FeatureTableSubstitution, FeatureTableSubstitutionRecord, FeatureVariationRecord,
};
use write_fonts_052::types::F2Dot14;

use crate::MAX_OVERLAID_CONDITIONS;

/// The conditions of a record: `(axis index, minimum, maximum)` in F2Dot14 bits, sorted by axis.
pub(crate) type Region = Vec<(u16, i16, i16)>;

/// The most lookups read while the records of the regions are made.
const MAX_WORK: usize = 1 << 24;

/// The whole of an axis.
const WHOLE: (i16, i16) = (-0x4000, 0x4000);

/// The lookups of each feature, by feature index.
type Lookups = BTreeMap<u16, BTreeSet<u16>>;

pub(crate) fn region(set: Option<&ConditionSet>) -> Region {
    let mut out: Region = set
        .into_iter()
        .flat_map(|s| &s.conditions)
        .map(|c| match &**c {
            Condition::Format1AxisRange(r) => (r.axis_index, r.filter_range_min_value.to_bits(), r.filter_range_max_value.to_bits()),
            // fea-rs writes no other format.
            _ => (u16::MAX, 0, 0),
        })
        .collect();
    out.sort_unstable();
    out
}

fn span(of: &Region, axis: u16) -> Option<(i16, i16)> {
    of.iter().find(|c| c.0 == axis).map(|c| (c.1, c.2))
}

/// Where `a` and `b` both hold; `None` when they share no more than a face.
fn meet(a: &Region, b: &Region) -> Option<Region> {
    let mut out = a.clone();
    for &(axis, min, max) in b {
        match out.iter_mut().find(|c| c.0 == axis) {
            Some(c) => {
                (c.1, c.2) = (c.1.max(min), c.2.min(max));
                if c.1 >= c.2 {
                    return None;
                }
            }
            None => out.push((axis, min, max)),
        }
    }
    out.sort_unstable();
    Some(out)
}

/// Whether `inner` lies in `outer`.
fn contains(outer: &Region, inner: &Region) -> bool {
    outer.iter().all(|&(axis, min, max)| {
        let (lo, hi) = span(inner, axis).unwrap_or(WHOLE);
        min <= lo && hi <= max
    })
}

/// `records` as they are when the first that holds anywhere has the lookups of all that hold there,
/// and one record for each region otherwise. An error says which limit was passed.
pub(crate) fn overlaid(records: Vec<FeatureVariationRecord>) -> Result<Vec<FeatureVariationRecord>, String> {
    let too_many = || format!("overlap in more than {MAX_OVERLAID_CONDITIONS} regions");
    let mut boxes: Vec<(Region, Lookups)> = Vec::new();
    let mut places: HashMap<Region, usize> = HashMap::new();
    let regions_of: Vec<Region> = records.iter().map(|r| region(r.condition_set.as_ref())).collect();
    for (record, own) in records.iter().zip(&regions_of) {
        let at = match places.get(own) {
            Some(at) => *at,
            None => {
                if boxes.len() >= MAX_OVERLAID_CONDITIONS {
                    return Err(too_many());
                }
                places.insert(own.clone(), boxes.len());
                boxes.push((own.clone(), Lookups::new()));
                boxes.len().saturating_sub(1)
            }
        };
        let Some((_, lookups)) = boxes.get_mut(at) else { continue };
        for s in record.feature_table_substitution.as_ref().into_iter().flat_map(|t| &t.substitutions) {
            lookups.entry(s.feature_index).or_default().extend(s.alternate_feature.lookup_list_indices.iter().copied());
        }
    }

    let mut regions: Vec<Region> = Vec::new();
    let mut known: HashSet<Region> = HashSet::new();
    for (own, _) in &boxes {
        let met: Vec<Region> = regions.iter().filter_map(|r| meet(r, own)).collect();
        for found in std::iter::once(own.clone()).chain(met) {
            if known.insert(found.clone()) {
                if regions.len() >= MAX_OVERLAID_CONDITIONS {
                    return Err(too_many());
                }
                regions.push(found);
            }
        }
    }

    let mut work = 0usize;
    let mut complete = true;
    // Of each region: the number of boxes it lies in, and what they give together.
    let mut made: Vec<(usize, &Region, Lookups)> = Vec::with_capacity(regions.len());
    for at in &regions {
        let mut all = Lookups::new();
        let mut holders = 0usize;
        for (_, lookups) in boxes.iter().filter(|(own, _)| contains(own, at)) {
            holders = holders.saturating_add(1);
            for (feature, list) in lookups {
                work = work.saturating_add(list.len().max(1));
                if work > MAX_WORK {
                    return Err("overlap with too many lookups".to_string());
                }
                all.entry(*feature).or_default().extend(list);
            }
        }
        if complete {
            let first = records.iter().zip(&regions_of).find(|(_, own)| contains(own, at));
            let substitutions = first.and_then(|(r, _)| r.feature_table_substitution.as_ref()).map(|t| &t.substitutions);
            complete = all.iter().all(|(feature, lookups)| {
                substitutions
                    .into_iter()
                    .flatten()
                    .any(|s| s.feature_index == *feature && lookups.iter().all(|l| s.alternate_feature.lookup_list_indices.contains(l)))
            });
        }
        made.push((holders, at, all));
    }
    if complete {
        return Ok(records);
    }
    // A region inside another lies in all the boxes of that one, and in more.
    made.sort_by_key(|(holders, ..)| std::cmp::Reverse(*holders));
    Ok(made
        .into_iter()
        .map(|(_, at, lookups)| {
            let conditions =
                at.iter().map(|&(axis, min, max)| ConditionFormat1::new(axis, F2Dot14::from_bits(min), F2Dot14::from_bits(max)).into()).collect();
            let substitutions = lookups
                .into_iter()
                .map(|(feature, list)| FeatureTableSubstitutionRecord::new(feature, Feature::new(None, list.into_iter().collect())))
                .collect();
            FeatureVariationRecord::new(Some(ConditionSet::new(conditions)), Some(FeatureTableSubstitution::new(substitutions)))
        })
        .collect())
}
