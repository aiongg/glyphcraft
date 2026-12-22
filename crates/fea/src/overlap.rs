//! Feature variation records whose conditions overlap, made into records of which the first that
//! holds has the lookups of all that hold: a shaper applies one record only, and fea-rs makes a record
//! of each condition set, with the features of that set alone.
//!
//! The rows' regions are every intersection of the records' boxes, those in more boxes first. The boxes
//! of one feature block are in an order of their own: the first that holds has all the rules of the
//! block that apply there, and a later one some of them again, in other lookups. So a region has of
//! each block the lookups of one box, and those of different blocks together.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use write_fonts_052::tables::layout::{
    Condition, ConditionFormat1, ConditionSet, Feature, FeatureTableSubstitution, FeatureTableSubstitutionRecord, FeatureVariationRecord,
};
use write_fonts_052::types::F2Dot14;

use crate::{MAX_OVERLAID_CONDITIONS, Tag};

/// The conditions of a record: `(axis index, minimum, maximum)` in F2Dot14 bits, sorted by axis.
pub(crate) type Region = Vec<(u16, i16, i16)>;

/// The regions of the `variation` blocks made of one feature block ([`crate::ConditionBlock`]).
pub(crate) struct Block {
    pub(crate) feature: Tag,
    /// Each once.
    pub(crate) regions: Vec<Region>,
    /// The languages only conditions name for the feature: the script (`None`: that of the first
    /// language system), the language, and the indexes of the regions whose rules name it.
    pub(crate) languages: Vec<(Option<Tag>, Tag, BTreeSet<usize>)>,
}

/// The most lookups read, and boxes of blocks looked at, while the records of the regions are made.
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

/// Where `a` and `b` both hold, if only at a limit they share; `None` when that is nowhere.
fn meet(a: &Region, b: &Region) -> Option<Region> {
    let mut out = Region::with_capacity(a.len().max(b.len()));
    let (mut left, mut right) = (a.iter().copied().peekable(), b.iter().copied().peekable());
    loop {
        let next = match (left.peek().copied(), right.peek().copied()) {
            (Some(x), Some(y)) if x.0 == y.0 => {
                left.next();
                right.next();
                let (min, max) = (x.1.max(y.1), x.2.min(y.2));
                if min > max {
                    return None;
                }
                (x.0, min, max)
            }
            (Some(x), y) if y.is_none_or(|y| x.0 < y.0) => {
                left.next();
                x
            }
            (_, Some(y)) => {
                right.next();
                y
            }
            (_, None) => return Some(out),
        };
        out.push(next);
    }
}

/// Whether `inner` lies in `outer`.
pub(crate) fn contains(outer: &Region, inner: &Region) -> bool {
    let mut rest = inner.iter().peekable();
    outer.iter().all(|&(axis, min, max)| {
        while rest.next_if(|c| c.0 < axis).is_some() {}
        let (lo, hi) = rest.peek().filter(|c| c.0 == axis).map_or(WHOLE, |c| (c.1, c.2));
        min <= lo && hi <= max
    })
}

/// `records` as they are when the first that holds anywhere has the lookups of all `blocks` that
/// hold there, and one record for each region otherwise. `feature` is the feature of an index. An error
/// says which limit was passed.
pub(crate) fn overlaid(
    records: Vec<FeatureVariationRecord>,
    blocks: &[Block],
    feature: impl Fn(u16) -> Option<Tag>,
) -> Result<Vec<FeatureVariationRecord>, String> {
    let too_many = || format!("overlap in more than {MAX_OVERLAID_CONDITIONS} regions");
    let mut boxes: Vec<(Region, Lookups)> = Vec::new();
    let mut places: HashMap<Region, usize> = HashMap::new();
    for record in &records {
        let own = region(record.condition_set.as_ref());
        let at = match places.get(&own) {
            Some(at) => *at,
            None => {
                if boxes.len() >= MAX_OVERLAID_CONDITIONS {
                    return Err(too_many());
                }
                places.insert(own.clone(), boxes.len());
                boxes.push((own, Lookups::new()));
                boxes.len().saturating_sub(1)
            }
        };
        let Some((_, lookups)) = boxes.get_mut(at) else { continue };
        for s in record.feature_table_substitution.as_ref().into_iter().flat_map(|t| &t.substitutions) {
            lookups.entry(s.feature_index).or_default().extend(s.alternate_feature.lookup_list_indices.iter().copied());
        }
    }
    // The boxes of each block, in its order. One that has no record has no rules of this table.
    let blocks: BTreeSet<(Tag, Vec<usize>)> = blocks
        .iter()
        .map(|b| (b.feature, b.regions.iter().filter_map(|r| places.get(r).copied()).collect::<Vec<_>>()))
        .filter(|b| !b.1.is_empty())
        .collect();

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
    let mut charge = |size: usize| {
        work = work.saturating_add(size);
        if work > MAX_WORK { Err("overlap with too many lookups".to_string()) } else { Ok(()) }
    };
    let mut complete = true;
    // Of each region: the number of boxes it lies in, and what the blocks give together.
    let mut made: Vec<(usize, &Region, Lookups)> = Vec::with_capacity(regions.len());
    for at in &regions {
        let holding: Vec<bool> = boxes.iter().map(|(own, _)| contains(own, at)).collect();
        let holds = |i: &usize| holding.get(*i).copied().unwrap_or(false);
        // The boxes that have the rules of each feature: of each of its blocks the first that holds.
        let mut chosen: BTreeMap<Tag, BTreeSet<usize>> = BTreeMap::new();
        for (tag, own) in &blocks {
            charge(own.len())?;
            if let Some(first) = own.iter().copied().find(holds) {
                chosen.entry(*tag).or_default().insert(first);
            }
        }
        // A record does not say which block of a feature its lookups are of.
        for (tag, own) in &blocks {
            if let Some(of) = chosen.get(tag).filter(|of| of.len() > 1)
                && own.iter().filter(|i| of.contains(*i)).count() > 1
            {
                return Err(format!("overlap in several blocks of the feature `{tag}`; write the rules of these blocks into one"));
            }
        }
        let mut all = Lookups::new();
        for i in chosen.values().flatten().collect::<BTreeSet<_>>() {
            let Some((_, lookups)) = boxes.get(*i) else { continue };
            for (index, list) in lookups {
                charge(list.len().max(1))?;
                if feature(*index).and_then(|tag| chosen.get(&tag)).is_some_and(|of| of.contains(i)) {
                    all.entry(*index).or_default().extend(list);
                }
            }
        }
        let first = holding.iter().position(|holds| *holds).and_then(|i| boxes.get(i));
        complete &= first.is_some_and(|(_, lookups)| *lookups == all);
        made.push((holding.iter().filter(|holds| **holds).count(), at, all));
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
