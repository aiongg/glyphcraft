//! Feature variations of `GSUB` and `GPOS`, merged (GlyphCraft's own rule: fontTools' merge refuses
//! fonts that have them).
//!
//! A font's feature variation records are tried in order and the first whose conditions all hold
//! applies its substitutions. Merged, every combination of "one record of each font that has
//! records, or none" becomes one record: its conditions are the chosen records' conditions
//! (equal ones once), its substitutions the chosen records' substitutions, moved to the merged
//! feature list. The combinations are ordered by the first font's record, then the second's, and so
//! on, "none" last, so the first combination that holds picks each font's first matching record,
//! as each font alone does. A combination whose axis ranges cannot hold together is left out, and
//! so is one whose condition set an earlier combination has (it could never apply), and the
//! combination of "none" for every font.
//!
//! A feature the merge builds from several fonts' features (one per tag of a script several fonts
//! share) is replaced as a whole: its alternate keeps the lookups of fonts that do not substitute
//! and takes the substituted lookups for the font that does.

use std::collections::{BTreeMap, BTreeSet};

use write_fonts::tables::layout::{
    Condition, ConditionSet, Feature, FeatureTableSubstitution, FeatureTableSubstitutionRecord, FeatureVariationRecord, FeatureVariations,
};

use crate::{Result, TablesError};

/// Most feature variation records a merged table may have.
pub(super) const MAX_RECORDS: usize = 4_096;

/// The lookups one font's feature contributes to a merged feature: (part, the feature's index in
/// the part, its lookups in the merged lookup list).
pub(super) type Segment = (usize, u16, Vec<u16>);

/// One feature variation record of a part: its conditions and its alternate features by feature
/// index of the part, their lookups moved to the merged lookup list.
pub(super) struct VarRecord {
    conditions: Vec<Condition>,
    subs: BTreeMap<u16, Feature>,
}

/// A record in the merged table: conditions and alternates by merged feature index.
pub(super) struct Combined {
    conditions: Vec<Condition>,
    subs: Vec<(u16, Feature)>,
}

impl Combined {
    /// Every lookup an alternate feature of the record uses.
    pub fn lookups(&self) -> impl Iterator<Item = u16> + '_ {
        self.subs.iter().flat_map(|(_, f)| f.lookup_list_indices.iter().copied())
    }
}

/// The records of one part. Lookup indices of the alternates move up by `offset`; `local_features`
/// and `local_lookups` bound the indices the part may use.
pub(super) fn read(
    variations: Option<FeatureVariations>,
    font: usize,
    local_features: usize,
    local_lookups: usize,
    offset: u16,
) -> Result<Vec<VarRecord>> {
    let Some(variations) = variations else { return Ok(Vec::new()) };
    if variations.feature_variation_records.len() > MAX_RECORDS {
        return Err(TablesError::TooLarge { what: "the feature variation records of a font", limit: MAX_RECORDS });
    }
    let mut out = Vec::with_capacity(variations.feature_variation_records.len());
    for record in variations.feature_variation_records {
        let conditions: Vec<Condition> =
            record.condition_set.into_inner().map(|s| s.conditions.into_iter().map(|c| c.into_inner()).collect()).unwrap_or_default();
        if conditions.iter().any(refers_to_store) {
            return Err(TablesError::Unsupported(format!("merging feature variations with a variable-value condition (font {})", font + 1)));
        }
        let mut subs = BTreeMap::new();
        for sub in record.feature_table_substitution.into_inner().map(|s| s.substitutions).unwrap_or_default() {
            if usize::from(sub.feature_index) >= local_features {
                return Err(TablesError::invalid(format!(
                    "a feature variation of font {} replaces feature {}, which does not exist",
                    font + 1,
                    sub.feature_index
                )));
            }
            let mut alternate = sub.alternate_feature.into_inner();
            for i in &mut alternate.lookup_list_indices {
                if usize::from(*i) >= local_lookups {
                    return Err(TablesError::invalid(format!("a feature variation of font {} points at lookup {i}, which does not exist", font + 1)));
                }
                *i = i.checked_add(offset).ok_or(TablesError::TooLarge { what: "the merged lookup count", limit: 65_535 })?;
            }
            subs.entry(sub.feature_index).or_insert(alternate);
        }
        out.push(VarRecord { conditions, subs });
    }
    Ok(out)
}

/// Whether a condition (or one nested in it) reads a variation store, whose indices merge cannot move.
fn refers_to_store(c: &Condition) -> bool {
    match c {
        Condition::Format1AxisRange(_) => false,
        Condition::Format2VariableValue(_) => true,
        Condition::Format3And(f) => f.conditions.iter().any(|c| refers_to_store(c)),
        Condition::Format4Or(f) => f.conditions.iter().any(|c| refers_to_store(c)),
        Condition::Format5Negate(f) => refers_to_store(&f.condition),
    }
}

/// Whether the axis ranges of top-level conditions leave a location that satisfies all of them.
fn satisfiable(conditions: &[Condition]) -> bool {
    let mut ranges: BTreeMap<u16, (f32, f32)> = BTreeMap::new();
    for c in conditions {
        if let Condition::Format1AxisRange(r) = c {
            let (lo, hi) = (r.filter_range_min_value.to_f32(), r.filter_range_max_value.to_f32());
            let e = ranges.entry(r.axis_index).or_insert((lo, hi));
            e.0 = e.0.max(lo);
            e.1 = e.1.min(hi);
        }
    }
    ranges.values().all(|(lo, hi)| lo <= hi)
}

/// The merged records. `parts` are the records of each part that has some; `segments[f]` are the
/// pieces of merged feature `f` (before unused features are dropped); `feature_map[f]` is its
/// index in the final list, `None` when dropped. Lookups of the alternates are still those of the
/// merged lookup list before unused lookups are dropped.
pub(super) fn combine(parts: &[(usize, Vec<VarRecord>)], segments: &[Vec<Segment>], feature_map: &[Option<u16>]) -> Result<Vec<Combined>> {
    let parts: Vec<&(usize, Vec<VarRecord>)> = parts.iter().filter(|(_, r)| !r.is_empty()).collect();
    let mut total = 1usize;
    for (_, records) in &parts {
        total = total.checked_mul(records.len() + 1).filter(|t| *t <= MAX_RECORDS + 1).ok_or(TablesError::TooLarge {
            what: "the merged feature variation records (one per combination of the fonts' records)",
            limit: MAX_RECORDS,
        })?;
    }
    let mut out: Vec<Combined> = Vec::new();
    let mut seen: BTreeSet<Vec<Condition>> = BTreeSet::new();
    // Counters, the first part the most significant; the value `len` is "none".
    let mut choice = vec![0usize; parts.len()];
    for _ in 0..total.saturating_sub(1) {
        let chosen: Vec<Option<(usize, &VarRecord)>> = parts.iter().zip(&choice).map(|((p, records), c)| records.get(*c).map(|r| (*p, r))).collect();
        let mut conditions: Vec<Condition> = Vec::new();
        for (_, r) in chosen.iter().flatten() {
            for c in &r.conditions {
                if !conditions.contains(c) {
                    conditions.push(c.clone());
                }
            }
        }
        if satisfiable(&conditions) {
            let mut key = conditions.clone();
            key.sort();
            if seen.insert(key) {
                out.push(Combined { subs: substitutions(&chosen, segments, feature_map), conditions });
            }
        }
        // Next combination.
        for (c, (_, records)) in choice.iter_mut().zip(&parts).rev() {
            if *c < records.len() {
                *c += 1;
                break;
            }
            *c = 0;
        }
    }
    Ok(out)
}

fn substitutions(chosen: &[Option<(usize, &VarRecord)>], segments: &[Vec<Segment>], feature_map: &[Option<u16>]) -> Vec<(u16, Feature)> {
    let alternate = |p: usize, k: u16| chosen.iter().flatten().find(|(q, _)| *q == p).and_then(|(_, r)| r.subs.get(&k));
    let mut subs = Vec::new();
    for (f, segs) in segments.iter().enumerate() {
        let Some(Some(new)) = feature_map.get(f) else { continue };
        if !segs.iter().any(|(p, k, _)| alternate(*p, *k).is_some()) {
            continue;
        }
        let feature = match segs.as_slice() {
            [(p, k, _)] => alternate(*p, *k).cloned().unwrap_or_else(|| Feature::new(None, Vec::new())),
            _ => {
                let mut lookups = Vec::new();
                for (p, k, own) in segs {
                    lookups.extend_from_slice(alternate(*p, *k).map_or(own.as_slice(), |a| a.lookup_list_indices.as_slice()));
                }
                Feature::new(None, lookups)
            }
        };
        subs.push((*new, feature));
    }
    subs
}

/// The table, with the alternates' lookups moved by `lookup_map` (the new index of each kept lookup).
pub(super) fn finish(combined: Vec<Combined>, lookup_map: &[Option<u16>]) -> Option<FeatureVariations> {
    if combined.is_empty() {
        return None;
    }
    let records = combined
        .into_iter()
        .map(|c| {
            let subs = c
                .subs
                .into_iter()
                .map(|(index, mut feature)| {
                    for i in &mut feature.lookup_list_indices {
                        *i = lookup_map.get(usize::from(*i)).copied().flatten().unwrap_or(*i);
                    }
                    FeatureTableSubstitutionRecord::new(index, feature)
                })
                .collect();
            FeatureVariationRecord::new(Some(ConditionSet::new(c.conditions)), Some(FeatureTableSubstitution::new(subs)))
        })
        .collect();
    Some(FeatureVariations::new(records))
}
