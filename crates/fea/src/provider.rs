//! Generated lookups ([`GeneratedLookups`]) checked and handed to fea-rs's feature writer
//! interface, which places them at the code's `# Automatic Code` markers or after the
//! hand-written lookups, as fontc does.
//!
//! fea-rs merges generated `GPOS` lookups only for `curs`, `kern`, `dist`, `abvm`, `blwm`,
//! `mark` and `mkmk`, and it panics when one lookup is claimed by two of its merge groups
//! (`curs`; `kern` with `dist`; each mark feature on its own), when a mark builder gets a base
//! before any mark of its class, and when a builder with no rules is built. [`check`] refuses
//! the first two; [`Provider`] leaves out lookups without rules.
//!
//! The lookups of `vkrn`, which fea-rs does not merge, are placed with the `kern` group: they are
//! also claimed for a script of our own ([`CLAIM_SCRIPT`]), which [`drop_claim`] takes out of the
//! finished table. [`crate::kerned_scripts`] claims the generated kerning likewise, and [`crate::contexts`] the lookups
//! that stand in for contextual rules.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use fea_rs::GlyphSet;
use fea_rs::compile::{FeatureBuilder, FeatureKey as FeaKey, FeatureProvider, LookupId, PendingLookup};
use write_fonts_052::tables::gpos::Gpos;
use write_fonts_052::tables::gpos::builders::{
    AnchorBuilder, CursivePosBuilder, MarkToBaseBuilder, MarkToLigBuilder, MarkToMarkBuilder, PairPosBuilder, ValueRecordBuilder,
};
use write_fonts_052::tables::gsub::Gsub;
use write_fonts_052::tables::gsub::builders::SingleSubBuilder;
use write_fonts_052::tables::layout::builders::{CaretValueBuilder, DeviceOrDeltas};
use write_fonts_052::tables::layout::{
    Condition as RawCondition, ConditionFormat1, ConditionSet, FeatureList, FeatureVariationRecord, LangSys, LookupFlag, Script, ScriptList,
};
use write_fonts_052::tables::variations::{RegionAxisCoordinates, VariationRegion};
use write_fonts_052::types::F2Dot14;

use crate::dialect::Dialect;
use crate::overlap::{Block, Region};
use crate::{Anchor, Condition, Diagnostic, GeneratedLookup, GeneratedLookups, GeneratedRules, GlyphId16, LookupFlags, Metric, Severity, Tag, Value};

/// Most distinct mark filtering sets the generated lookups may use; the code's own sets and
/// these share one 16-bit index space.
const MAX_FILTER_SETS: usize = 4_096;

/// Vertical kerning.
const VKRN: Tag = Tag::new(b"vkrn");
/// The script shapers read for a script without a record.
const DEFAULT_SCRIPT: Tag = Tag::new(b"DFLT");
/// The script `vkrn`'s lookups are claimed for until the table is finished.
const CLAIM_SCRIPT: Tag = Tag::new(b"~fc~");

/// Which merge group of fea-rs a generated feature belongs to; `None` for a tag fea-rs does
/// not merge.
fn merge_group(tag: Tag) -> Option<&'static str> {
    match &tag.to_be_bytes() {
        b"curs" => Some("curs"),
        b"kern" | b"dist" | b"vkrn" => Some("kern"),
        b"abvm" => Some("abvm"),
        b"blwm" => Some("blwm"),
        b"mark" => Some("mark"),
        b"mkmk" => Some("mkmk"),
        _ => None,
    }
}

/// Refuses generated lookups fea-rs cannot take: glyphs outside the font, values that need a
/// variable font, features it does not merge, a lookup shared between merge groups, counts
/// over the limits.
pub(crate) fn check(generated: &GeneratedLookups, glyph_count: usize, rules_limit: usize, ligature_components: usize) -> Result<(), Diagnostic> {
    let refuse = |m: String| Err(Diagnostic::request(Severity::Error, m));
    if generated.lookups.len() > crate::MAX_GENERATED_LOOKUPS {
        return refuse(format!("at most {} generated lookups are allowed", crate::MAX_GENERATED_LOOKUPS));
    }
    let rules_limit = rules_limit.min(crate::MAX_GENERATED_RULES);
    if generated.rule_count() > rules_limit {
        return refuse(format!("the generated lookups have more than {rules_limit} rules"));
    }
    if let Some(problem) = feature_variation_problem(generated, glyph_count) {
        return refuse(problem);
    }
    let mut owner: BTreeMap<usize, &'static str> = BTreeMap::new();
    for (key, indices) in &generated.features {
        let Some(group) = merge_group(key.feature) else {
            return refuse(format!("the feature `{}` cannot hold generated lookups", key.feature));
        };
        for &i in indices {
            if i >= generated.lookups.len() {
                return refuse(format!("the feature `{}` names generated lookup {i}, which does not exist", key.feature));
            }
            if owner.insert(i, group).is_some_and(|g| g != group) {
                return refuse(format!("generated lookup {i} is used by features that are merged separately"));
            }
        }
    }
    let filter_sets: HashSet<&Vec<GlyphId16>> = generated.lookups.iter().filter_map(|l| l.filter_set.as_ref()).collect();
    if filter_sets.len() > MAX_FILTER_SETS {
        return refuse(format!("the generated lookups use more than {MAX_FILTER_SETS} mark filtering sets"));
    }
    let stand_ins = generated.lookups.iter().map(|l| if let GeneratedRules::Context { rules } = &l.rules { rules.len() } else { 0 });
    if generated.lookups.len().saturating_add(stand_ins.fold(0, usize::saturating_add)) > crate::MAX_GENERATED_LOOKUPS {
        return refuse(format!("at most {} generated lookups are allowed", crate::MAX_GENERATED_LOOKUPS));
    }
    let glyph_ok = |g: &GlyphId16| usize::from(g.to_u16()) < glyph_count;
    for (i, lookup) in generated.lookups.iter().enumerate() {
        let glyphs_ok = lookup_glyphs(lookup).all(|g| glyph_ok(&g)) && lookup.filter_set.iter().flatten().all(glyph_ok);
        if !glyphs_ok {
            return refuse(format!("generated lookup {i} names a glyph the font does not have"));
        }
        if lookup.joined && !i.checked_sub(1).and_then(|p| generated.lookups.get(p)).is_some_and(|before| joins(before, lookup)) {
            return refuse(format!("generated lookup {i} cannot be part of the lookup before it"));
        }
        if let Some(problem) = lookup_metrics(lookup).find_map(|m| metric_problem(m, &generated.axes)) {
            return refuse(format!("generated lookup {i}: {problem}"));
        }
        if let GeneratedRules::MarkToLigature { ligatures, .. } = &lookup.rules
            && ligatures.iter().any(|(_, c)| c.len() > ligature_components)
        {
            return refuse(format!("a generated ligature may have at most {ligature_components} components"));
        }
    }
    let carets_ok = generated
        .carets
        .iter()
        .all(|(g, c)| glyph_ok(g) && c.len() <= ligature_components && c.iter().all(|m| metric_problem(m, &generated.axes).is_none()));
    if generated.axes.len() > crate::MAX_AXES {
        return refuse(format!("a variable font may have at most {} axes", crate::MAX_AXES));
    }
    if !carets_ok || !generated.glyph_classes.keys().all(glyph_ok) {
        return refuse(
            "the generated glyph classes or carets name a glyph the font does not have, or a caret has deltas the font cannot take".into(),
        );
    }
    Ok(())
}

/// Why fea-rs cannot take the feature variations of `generated`, or `None` when it can: they
/// need a variable font, conditions on its axes with finite ranges within -1 to 1 and at most
/// one per axis, glyphs of the font, and at most [`crate::MAX_FEATURE_VARIATIONS`] records.
fn feature_variation_problem(generated: &GeneratedLookups, glyph_count: usize) -> Option<String> {
    let variations = &generated.feature_variations;
    if variations.is_empty() {
        return None;
    }
    if generated.axes.is_empty() {
        return Some("feature variations need a variable font".into());
    }
    if variations.len() > crate::MAX_FEATURE_VARIATIONS {
        return Some(format!("at most {} feature variations are allowed", crate::MAX_FEATURE_VARIATIONS));
    }
    for v in variations {
        let mut seen: Vec<Tag> = Vec::with_capacity(v.conditions.len());
        for c in &v.conditions {
            if !generated.axes.contains(&c.axis) || seen.contains(&c.axis) {
                return Some(format!("a feature variation names the axis `{}` twice or one the font does not have", c.axis));
            }
            seen.push(c.axis);
            let ok = c.min.is_finite() && c.max.is_finite() && (-1.0..=1.0).contains(&c.min) && (-1.0..=1.0).contains(&c.max) && c.min <= c.max;
            if !ok {
                return Some("a feature variation condition is not a range within -1 to 1".into());
            }
        }
        if v.substitutions.iter().any(|(a, b)| usize::from(a.to_u16()) >= glyph_count || usize::from(b.to_u16()) >= glyph_count) {
            return Some("a feature variation substitutes a glyph the font does not have".into());
        }
    }
    None
}

/// The condition set of `conditions`, axes as indices into `axes` (in `fvar` order), sorted by
/// axis index. [`feature_variation_problem`] has checked every axis is one of `axes`.
fn condition_set(conditions: &[Condition], axes: &[Tag]) -> ConditionSet {
    let mut indexed: Vec<(u16, F2Dot14, F2Dot14)> = conditions
        .iter()
        .filter_map(|c| {
            let axis = u16::try_from(axes.iter().position(|a| *a == c.axis)?).ok()?;
            Some((axis, F2Dot14::from_f64(c.min), F2Dot14::from_f64(c.max)))
        })
        .collect();
    indexed.sort_by_key(|c| c.0);
    ConditionSet::new(indexed.into_iter().map(|(axis, min, max)| ConditionFormat1::new(axis, min, max).into()).collect())
}

/// What orders feature variation records: each condition's axis index and range.
pub(crate) fn condition_key(set: &ConditionSet) -> Vec<(u16, i16, i16)> {
    set.conditions
        .iter()
        .map(|c| match &**c {
            RawCondition::Format1AxisRange(r) => (r.axis_index, r.filter_range_min_value.to_bits(), r.filter_range_max_value.to_bits()),
            _ => (u16::MAX, 0, 0),
        })
        .collect()
}

/// Adds the feature variations: one single-substitution lookup per distinct substitution list,
/// at the front of the lookup list when the feature is `rvrn` alone (it runs before every other
/// feature), and the records under every tag the variations name.
fn add_feature_variations(builder: &mut FeatureBuilder, generated: &GeneratedLookups, under: &HashMap<Tag, Tag>) {
    let mut tags: Vec<Tag> = generated.feature_variations.iter().map(|v| v.tag).collect();
    tags.sort();
    tags.dedup();
    let front = tags == [Tag::new(b"rvrn")];
    let mut lookups: BTreeMap<Vec<(GlyphId16, GlyphId16)>, LookupId> = BTreeMap::new();
    let mut conditions: Vec<(ConditionSet, Vec<LookupId>)> = Vec::with_capacity(generated.feature_variations.len());
    // fea-rs keeps one entry for a condition set, so those with equal sets are one.
    let mut places: HashMap<Vec<(u16, i16, i16)>, usize> = HashMap::new();
    for v in &generated.feature_variations {
        let mut subs = v.substitutions.clone();
        subs.sort();
        subs.dedup_by_key(|s| s.0);
        let mut ids = Vec::new();
        if !subs.is_empty() {
            let id = match lookups.get(&subs) {
                Some(id) => *id,
                None => {
                    let mut sub = SingleSubBuilder::default();
                    for (from, to) in &subs {
                        sub.insert(*from, *to);
                    }
                    let id = builder.add_lookup(PendingLookup::new(vec![sub], LookupFlag::empty(), None).at_front_of_list(front));
                    lookups.insert(subs, id);
                    id
                }
            };
            ids.push(id);
        }
        let set = condition_set(&v.conditions, &generated.axes);
        // A record under several features comes as one entry per feature.
        match places.get(&condition_key(&set)).and_then(|at| conditions.get_mut(*at)) {
            Some((_, known)) => {
                ids.retain(|id| !known.contains(id));
                known.append(&mut ids);
            }
            None => {
                places.insert(condition_key(&set), conditions.len());
                conditions.push((set, ids));
            }
        }
    }
    for tag in &mut tags {
        if let Some(stand_in) = under.get(tag) {
            *tag = *stand_in;
        }
    }
    builder.add_feature_variations(tags, conditions);
}

/// Puts the records of `gsub`'s feature variations in the order of `generated`'s: the first record
/// whose conditions hold is the one applied, and fea-rs keeps its records unordered. Records the
/// code made go after.
pub(crate) fn order_feature_variations(gsub: &mut Gsub, generated: &GeneratedLookups) {
    let Some(fv) = gsub.feature_variations.as_mut() else { return };
    sort_as_generated(&mut fv.feature_variation_records, generated);
}

fn sort_as_generated(records: &mut [FeatureVariationRecord], generated: &GeneratedLookups) {
    let mut order: HashMap<Vec<(u16, i16, i16)>, usize> = HashMap::new();
    for (n, v) in generated.feature_variations.iter().enumerate() {
        order.entry(record_key(Some(&condition_set(&v.conditions, &generated.axes)))).or_insert(n);
    }
    records.sort_by_cached_key(|r| order.get(&record_key(r.condition_set.as_ref())).copied().unwrap_or(usize::MAX));
}

/// The conditions of a set whatever their order.
fn record_key(set: Option<&ConditionSet>) -> Vec<(u16, i16, i16)> {
    let mut key = set.map(condition_key).unwrap_or_default();
    key.sort_unstable();
    key
}

/// Joins the records of the code's `variation` blocks and those of the generated feature variations,
/// whose features are under the tags of `under`. A shaper takes the first record that holds, so
/// where one of each holds there has to be one with the lookups of both ([`with_pairs`]). The code's
/// own records are overlaid first ([`overlay_code`]). An error when that is more than [`crate::MAX_FEATURE_VARIATIONS`].
pub(crate) fn join_feature_variations(gsub: &mut Gsub, dialect: &Dialect, overlaid: &[Block], generated: &GeneratedLookups) -> Result<(), String> {
    let under = &dialect.generated;
    let features = &gsub.feature_list.feature_records;
    let stand_ins: HashSet<Tag> = under.values().copied().collect();
    let is_generated = |index: u16| features.get(usize::from(index)).is_some_and(|r| stand_ins.contains(&r.feature_tag));
    let Some(fv) = gsub.feature_variations.as_mut() else { return Ok(()) };
    let (mut code, mut made) = (Vec::new(), Vec::new());
    for record in std::mem::take(&mut fv.feature_variation_records) {
        let of = |want: bool| {
            let mut record = record.clone();
            if let Some(table) = record.feature_table_substitution.as_mut() {
                table.substitutions.retain(|s| is_generated(s.feature_index) == want);
            }
            record
        };
        let count = |record: &FeatureVariationRecord| record.feature_table_substitution.as_ref().map_or(0, |t| t.substitutions.len());
        let (theirs, ours) = (of(false), of(true));
        // A record of the code that substitutes nothing still keeps later ones from applying.
        if count(&ours) == 0 {
            code.push(theirs);
        } else {
            if count(&theirs) > 0 {
                code.push(theirs);
            }
            made.push(ours);
        }
    }
    sort_as_generated(&mut made, generated);
    overlay_code(&mut code, &gsub.feature_list, dialect, overlaid)?;
    let conditions = code.len();
    fv.feature_variation_records = with_pairs(code, made).ok_or_else(|| {
        let tags = under.keys().map(Tag::to_string).collect::<BTreeSet<_>>().into_iter().collect::<Vec<_>>().join("`, `");
        format!(
            "the generated substitutions of the feature `{tags}` under their conditions and the {conditions} conditions of the `variation` blocks \
             need more than {} condition sets together",
            crate::MAX_FEATURE_VARIATIONS
        )
    })?;
    Ok(())
}

/// A record for each pair of `first` and `second` whose conditions can hold together, in the order
/// of `first` and then `second`, then each kind alone; `None` when that could be more than
/// [`crate::MAX_FEATURE_VARIATIONS`].
fn with_pairs(first: Vec<FeatureVariationRecord>, second: Vec<FeatureVariationRecord>) -> Option<Vec<FeatureVariationRecord>> {
    let total = first.len().saturating_mul(second.len()).saturating_add(first.len()).saturating_add(second.len());
    if total > crate::MAX_FEATURE_VARIATIONS {
        return None;
    }
    let mut out = Vec::new();
    for one in &first {
        out.extend(second.iter().filter_map(|other| both(one, other)));
    }
    out.extend(first);
    out.extend(second);
    // Behind a record with the same conditions a record never applies.
    let mut seen = HashSet::new();
    out.retain(|r| seen.insert(record_key(r.condition_set.as_ref())));
    Some(out)
}

/// Makes the substitutions of the `overlaid` blocks apply together ([`crate::overlap`]), and beside
/// those of other `variation` blocks, of which the first record that holds stays the one applied.
pub(crate) fn overlay_code(
    records: &mut Vec<FeatureVariationRecord>,
    features: &FeatureList,
    dialect: &Dialect,
    overlaid: &[Block],
) -> Result<(), String> {
    if overlaid.is_empty() {
        return Ok(());
    }
    let tag_of = |index: u16| {
        let tag = features.feature_records.get(usize::from(index))?.feature_tag;
        Some(dialect.own.get(&tag).copied().unwrap_or(tag))
    };
    let mut lowered: HashMap<&Region, HashSet<Tag>> = HashMap::new();
    for block in overlaid {
        for region in &block.regions {
            lowered.entry(region).or_default().insert(block.feature);
        }
    }
    let (mut ours, mut others) = (Vec::new(), Vec::new());
    for record in std::mem::take(records) {
        let tags = lowered.get(&crate::overlap::region(record.condition_set.as_ref()));
        let of = |want: bool| {
            let mut record = record.clone();
            if let Some(table) = record.feature_table_substitution.as_mut() {
                table.substitutions.retain(|s| tag_of(s.feature_index).zip(tags).is_some_and(|(tag, tags)| tags.contains(&tag)) == want);
            }
            record
        };
        let substitutes = |record: &FeatureVariationRecord| record.feature_table_substitution.as_ref().is_some_and(|t| !t.substitutions.is_empty());
        let (own, rest) = (of(true), of(false));
        // A record of other blocks that substitutes nothing still keeps later ones from applying.
        let has_own = substitutes(&own);
        if substitutes(&rest) || !has_own {
            others.push(rest);
        }
        if has_own {
            ours.push(own);
        }
    }
    if ours.is_empty() {
        *records = others;
        return Ok(());
    }
    let tags: BTreeSet<String> = ours
        .iter()
        .filter_map(|r| r.feature_table_substitution.as_ref())
        .flat_map(|t| &t.substitutions)
        .filter_map(|s| tag_of(s.feature_index))
        .map(|tag| tag.to_string())
        .collect();
    let refused = |why: String| {
        let tags = tags.iter().cloned().collect::<Vec<_>>().join("`, `");
        format!("the conditions of the features `{tags}` {why}")
    };
    let ours = crate::overlap::overlaid(ours, overlaid, tag_of).map_err(refused)?;
    *records = if others.is_empty() {
        ours
    } else {
        with_pairs(ours, others)
            .ok_or_else(|| refused(format!("and those of the `variation` blocks need more than {} condition sets", crate::MAX_FEATURE_VARIATIONS)))?
    };
    Ok(())
}

/// The record that holds where `first` and `second` both do, with the substitutions of both; `None`
/// when there is no such place.
fn both(first: &FeatureVariationRecord, second: &FeatureVariationRecord) -> Option<FeatureVariationRecord> {
    let mut set = first.condition_set.as_ref().cloned().unwrap_or_default();
    for other in second.condition_set.as_ref().into_iter().flat_map(|s| &s.conditions) {
        let RawCondition::Format1AxisRange(theirs) = &**other else { return None };
        let same = set.conditions.iter_mut().find_map(|c| match &mut **c {
            RawCondition::Format1AxisRange(mine) if mine.axis_index == theirs.axis_index => Some(mine),
            _ => None,
        });
        match same {
            Some(mine) => {
                mine.filter_range_min_value = mine.filter_range_min_value.max(theirs.filter_range_min_value);
                mine.filter_range_max_value = mine.filter_range_max_value.min(theirs.filter_range_max_value);
                if mine.filter_range_min_value > mine.filter_range_max_value {
                    return None;
                }
            }
            None => set.conditions.push(other.clone()),
        }
    }
    let mut out = second.clone();
    if let (Some(table), Some(more)) = (out.feature_table_substitution.as_mut(), first.feature_table_substitution.as_ref()) {
        table.substitutions.extend(more.substitutions.iter().cloned());
        table.substitutions.sort_by_key(|s| s.feature_index);
        // A shaper takes one substitution of a feature.
        table.substitutions.dedup_by(|next, kept| {
            let same = next.feature_index == kept.feature_index;
            if same {
                let lookups = &mut kept.alternate_feature.lookup_list_indices;
                lookups.extend(next.alternate_feature.lookup_list_indices.iter().copied());
                lookups.sort_unstable();
                lookups.dedup();
            }
            same
        });
    }
    out.condition_set.set(set);
    Some(out)
}

/// Whether `next` can share the lookup of `before`.
fn joins(before: &GeneratedLookup, next: &GeneratedLookup) -> bool {
    let kind = matches!(
        (&before.rules, &next.rules),
        (GeneratedRules::MarkToBase { .. }, GeneratedRules::MarkToBase { .. })
            | (GeneratedRules::MarkToLigature { .. }, GeneratedRules::MarkToLigature { .. })
    );
    kind && before.flags == next.flags && before.filter_set == next.filter_set
}

fn lookup_glyphs(lookup: &GeneratedLookup) -> Box<dyn Iterator<Item = GlyphId16> + '_> {
    match &lookup.rules {
        GeneratedRules::Pair { glyph_pairs, class_pairs } => Box::new(
            glyph_pairs.iter().flat_map(|p| [p.left, p.right]).chain(class_pairs.iter().flat_map(|p| p.left.iter().chain(&p.right).copied())),
        ),
        GeneratedRules::MarkToBase { marks, bases } | GeneratedRules::MarkToMark { marks, bases } => {
            Box::new(marks.iter().chain(bases).map(|(g, _)| *g))
        }
        GeneratedRules::MarkToLigature { marks, ligatures } => Box::new(marks.iter().map(|(g, _)| *g).chain(ligatures.iter().map(|(g, _)| *g))),
        GeneratedRules::Cursive { glyphs } => Box::new(glyphs.iter().map(|(g, _, _)| *g)),
        GeneratedRules::Context { rules } => Box::new(rules.iter().flat_map(|r| r.before.iter().chain(&r.after).flatten().chain(&r.glyphs).copied())),
    }
}

/// Why fea-rs cannot take `m`'s deltas in a font with `axes`, or `None` when it can: deltas need
/// a variable font, regions must name its axes with finite tents within -1 to 1, and the count
/// is capped.
fn metric_problem(m: &Metric, axes: &[Tag]) -> Option<String> {
    if !m.is_variable() {
        return None;
    }
    if axes.is_empty() {
        return Some("values with deltas need a variable font".into());
    }
    if m.deltas.len() > crate::MAX_DELTAS {
        return Some(format!("a value has more than {} deltas", crate::MAX_DELTAS));
    }
    for (region, _) in &m.deltas {
        if region.0.len() > axes.len() {
            return Some("a region has more axes than the font".into());
        }
        for a in &region.0 {
            if !axes.contains(&a.axis) {
                return Some(format!("a region names the axis `{}`, which the font does not have", a.axis));
            }
            let ok = [a.start, a.peak, a.end].iter().all(|v| v.is_finite() && (-1.0..=1.0).contains(v)) && a.start <= a.peak && a.peak <= a.end;
            if !ok {
                return Some("a region's tent is not within -1 to 1 or not in order".into());
            }
        }
    }
    None
}

fn lookup_metrics(lookup: &GeneratedLookup) -> Box<dyn Iterator<Item = &Metric> + '_> {
    fn value(v: &Value) -> impl Iterator<Item = &Metric> {
        [&v.x_placement, &v.y_placement, &v.x_advance, &v.y_advance].into_iter().flatten()
    }
    fn anchor(a: &Anchor) -> impl Iterator<Item = &Metric> {
        [&a.x, &a.y].into_iter()
    }
    match &lookup.rules {
        GeneratedRules::Pair { glyph_pairs, class_pairs } => {
            Box::new(glyph_pairs.iter().flat_map(|p| value(&p.value)).chain(class_pairs.iter().flat_map(|p| value(&p.value))))
        }
        GeneratedRules::MarkToBase { marks, bases } | GeneratedRules::MarkToMark { marks, bases } => {
            Box::new(marks.iter().chain(bases).flat_map(|(_, a)| anchor(a)))
        }
        GeneratedRules::MarkToLigature { marks, ligatures } => {
            Box::new(marks.iter().flat_map(|(_, a)| anchor(a)).chain(ligatures.iter().flat_map(|(_, c)| c.iter().flatten().flat_map(anchor))))
        }
        GeneratedRules::Cursive { glyphs } => Box::new(glyphs.iter().flat_map(|(_, e, x)| e.iter().chain(x).flat_map(anchor))),
        GeneratedRules::Context { rules } => Box::new(rules.iter().filter_map(|r| r.value.as_ref()).flat_map(value)),
    }
}

/// The feature writer fea-rs calls once per compile. Only built from lookups [`check`] passed.
pub(crate) struct Provider<'a> {
    pub generated: &'a GeneratedLookups,
    /// [`crate::dialect::Dialect::generated`].
    pub under: &'a HashMap<Tag, Tag>,
    /// The generated kerning is claimed for [`crate::kerned_scripts::CLAIM_SCRIPT`].
    pub claim_kerning: bool,
}

impl FeatureProvider for Provider<'_> {
    fn add_features(&self, builder: &mut FeatureBuilder) {
        let generated = self.generated;
        // One lookup for each entry and those joined to it, under the index of each.
        let mut contexts: Vec<LookupId> = Vec::new();
        let ids: Vec<Option<LookupId>> = generated
            .lookups
            .chunk_by(|_, next| next.joined)
            .flat_map(|run| std::iter::repeat_n(add_lookup(builder, run, &generated.axes, &mut contexts), run.len()))
            .collect();
        for (key, indices) in &generated.features {
            let lookups: Vec<LookupId> = indices.iter().filter_map(|&i| ids.get(i).copied().flatten()).collect::<BTreeSet<_>>().into_iter().collect();
            if !lookups.is_empty() {
                builder.add_feature(FeaKey::new(key.feature, key.language, key.script), lookups);
            }
        }
        let lookups_of = |wanted: &dyn Fn(Tag) -> bool| -> Vec<LookupId> {
            let keys = generated.features.iter().filter(|(key, _)| wanted(key.feature));
            let lookups: BTreeSet<LookupId> = keys.flat_map(|(_, indices)| indices.iter().filter_map(|&i| ids.get(i).copied().flatten())).collect();
            lookups.into_iter().collect()
        };
        let mut claim = |script: Tag, lookups: Vec<LookupId>| {
            if !lookups.is_empty() {
                let has = |tag: Tag| generated.features.keys().any(|key| key.feature == tag);
                // A tag the kern group holds anyway, so the claim does not change where the group goes.
                let tag = if !has(Tag::new(b"kern")) && has(Tag::new(b"dist")) { Tag::new(b"dist") } else { Tag::new(b"kern") };
                builder.add_feature(FeaKey::new(tag, Tag::new(b"dflt"), script), lookups);
            }
        };
        claim(crate::contexts::CLAIM_SCRIPT, contexts);
        claim(CLAIM_SCRIPT, lookups_of(&|tag| tag == VKRN));
        if self.claim_kerning {
            claim(crate::kerned_scripts::CLAIM_SCRIPT, lookups_of(&|tag| merge_group(tag) == Some("kern")));
        }
        for &tag in &generated.append {
            builder.force_append(tag);
        }
        if !generated.feature_variations.is_empty() {
            add_feature_variations(builder, generated, self.under);
        }
        // A `table GDEF` block of the code replaces the generated carets only when it states carets itself.
        if builder.gdef().is_none_or(|g| g.ligature_pos.is_empty()) && !generated.carets.is_empty() {
            let carets = generated
                .carets
                .iter()
                .map(|(g, c)| {
                    (
                        *g,
                        c.iter()
                            .map(|m| CaretValueBuilder::Coordinate {
                                default: m.default,
                                deltas: deltas(m, &generated.axes).unwrap_or(DeviceOrDeltas::None),
                            })
                            .collect(),
                    )
                })
                .collect();
            builder.add_lig_carets(carets);
        }
    }
}

/// Whether `generated` holds vertical kerning, whose lookups are claimed for [`CLAIM_SCRIPT`].
pub(crate) fn has_claim(generated: &GeneratedLookups) -> bool {
    generated.features.keys().any(|key| key.feature == VKRN)
}

/// Takes the script `vkrn`'s lookups were claimed for out of `gpos`, with the features only it has, and the language
/// systems that hold nothing but the generated `vkrn`: shapers read one record, so one of those would hide the kerning
/// and the other positioning of the record it stands before, which has `vkrn` too.
pub(crate) fn drop_claim(gpos: &mut Gpos) {
    let scripts = &mut gpos.script_list.script_records;
    let Some(at) = scripts.iter().position(|r| r.script_tag == CLAIM_SCRIPT) else { return };
    let mut dropped: BTreeSet<u16> = BTreeSet::new();
    for_lang_systems(&mut scripts.remove(at).script, |lang| dropped.extend(lang.feature_indices.iter().copied()));
    let features = &gpos.feature_list.feature_records;
    let lookups = move |index: usize| features.get(index).map(|r| r.feature.lookup_list_indices.as_slice());
    let claimed: Vec<&[u16]> = dropped.iter().filter_map(|i| lookups(usize::from(*i))).collect();
    let vertical: BTreeSet<u16> = features
        .iter()
        .enumerate()
        .filter(|(at, r)| r.feature_tag == VKRN && lookups(*at).is_some_and(|l| claimed.contains(&l)))
        .filter_map(|(at, _)| u16::try_from(at).ok())
        .collect();
    let bare = |lang: &LangSys| {
        lang.required_feature_index == u16::MAX && !lang.feature_indices.is_empty() && lang.feature_indices.iter().all(|i| vertical.contains(i))
    };
    scripts.retain_mut(|r| {
        let default = r.script_tag == DEFAULT_SCRIPT;
        let script: &mut Script = &mut r.script;
        let languages = script.lang_sys_records.iter().map(|l| &*l.lang_sys);
        if !default && script.default_lang_sys.as_ref().into_iter().chain(languages).all(bare) {
            return false;
        }
        if script.default_lang_sys.as_ref().is_some() {
            script.lang_sys_records.retain(|l| !bare(&l.lang_sys));
        }
        true
    });
    drop_unreferenced(gpos, dropped);
}

/// Takes those of the features `dropped` that no language system has out of `gpos`.
pub(crate) fn drop_unreferenced(gpos: &mut Gpos, mut dropped: BTreeSet<u16>) {
    for record in &mut gpos.script_list.script_records {
        for_lang_systems(&mut record.script, |lang| {
            dropped.remove(&lang.required_feature_index);
            lang.feature_indices.iter().for_each(|i| {
                dropped.remove(i);
            });
        });
    }
    if dropped.is_empty() {
        return;
    }
    remove_features(&mut gpos.feature_list, &mut gpos.script_list, &dropped);
    if let Some(variations) = gpos.feature_variations.as_mut() {
        for record in &mut variations.feature_variation_records {
            if let Some(table) = record.feature_table_substitution.as_mut() {
                table.substitutions.iter_mut().for_each(|s| renumber(&mut s.feature_index, &dropped));
            }
        }
    }
}

/// Takes the features at the indexes `dropped` out of a table's feature list and out of every
/// language system.
pub(crate) fn remove_features(features: &mut FeatureList, scripts: &mut ScriptList, dropped: &BTreeSet<u16>) {
    if dropped.is_empty() {
        return;
    }
    for record in scripts.script_records.iter_mut() {
        for_lang_systems(&mut record.script, |lang| {
            if dropped.contains(&lang.required_feature_index) {
                lang.required_feature_index = u16::MAX;
            }
            if lang.required_feature_index != u16::MAX {
                renumber(&mut lang.required_feature_index, dropped);
            }
            lang.feature_indices.retain(|i| !dropped.contains(i));
            lang.feature_indices.iter_mut().for_each(|i| renumber(i, dropped));
        });
    }
    let mut index = 0u16;
    features.feature_records.retain(|_| {
        let keep = !dropped.contains(&index);
        index = index.saturating_add(1);
        keep
    });
}

/// The index feature `i` has once the features at the indexes `dropped` are gone.
fn renumber(i: &mut u16, dropped: &BTreeSet<u16>) {
    *i = i.saturating_sub(u16::try_from(dropped.range(..*i).count()).unwrap_or(0));
}

pub(crate) fn for_lang_systems(script: &mut Script, mut f: impl FnMut(&mut LangSys)) {
    if let Some(lang) = script.default_lang_sys.as_mut() {
        f(lang);
    }
    for record in &mut script.lang_sys_records {
        f(&mut record.lang_sys);
    }
}

/// Adds the lookup of an entry and those joined to it ([`GeneratedLookup::joined`]); `None` when it has no rules, which
/// fea-rs cannot build. The lookups that stand in for contextual rules are added to `contexts` too.
fn add_lookup(builder: &mut FeatureBuilder, run: &[GeneratedLookup], axes: &[Tag], contexts: &mut Vec<LookupId>) -> Option<LookupId> {
    let lookup = run.first()?;
    let value = |v: &Value| value(v, axes);
    let anchor = |a: &Anchor| anchor(a, axes);
    let mut bits = lookup.flags.0;
    if lookup.filter_set.is_some() {
        bits |= LookupFlags::USE_MARK_FILTERING_SET;
    }
    let flags = LookupFlag::from_bits_truncate(bits);
    let filter: Option<GlyphSet> = lookup.filter_set.as_ref().map(|s| s.iter().copied().collect());
    match &lookup.rules {
        GeneratedRules::Pair { glyph_pairs, class_pairs } => {
            let mut sub = PairPosBuilder::default();
            for p in glyph_pairs {
                sub.insert_pair(p.left, value(&p.value), p.right, ValueRecordBuilder::new());
            }
            for p in class_pairs.iter().filter(|p| !p.left.is_empty() && !p.right.is_empty()) {
                sub.insert_classes(p.left.iter().copied().collect(), value(&p.value), p.right.iter().copied().collect(), ValueRecordBuilder::new());
            }
            (!sub.is_empty()).then(|| builder.add_lookup(PendingLookup::new(vec![sub], flags, filter)))
        }
        GeneratedRules::MarkToBase { .. } => {
            // An entry without marks or bases adds nothing: the mark writers leave it out.
            let parts: Vec<_> = run
                .iter()
                .filter_map(|l| match &l.rules {
                    GeneratedRules::MarkToBase { marks, bases } if !marks.is_empty() && !bases.is_empty() => Some((l.class.as_str(), marks, bases)),
                    _ => None,
                })
                .collect();
            if parts.is_empty() {
                return None;
            }
            let mut sub = MarkToBaseBuilder::default();
            // The builder numbers classes from the marks, so bases come after them.
            for (class, marks, _) in &parts {
                for (g, a) in marks.iter() {
                    // A mark already in the lookup keeps its first anchor, as the mark writers do.
                    let _ = sub.insert_mark(*g, class, anchor(a));
                }
            }
            for (class, _, bases) in &parts {
                for (g, a) in bases.iter() {
                    sub.insert_base(*g, class, anchor(a));
                }
            }
            Some(builder.add_lookup(PendingLookup::new(vec![sub], flags, filter)))
        }
        GeneratedRules::MarkToMark { marks, bases } => {
            if marks.is_empty() || bases.is_empty() {
                return None;
            }
            let mut sub = MarkToMarkBuilder::default();
            for (g, a) in marks {
                let _ = sub.insert_mark1(*g, &lookup.class, anchor(a));
            }
            for (g, a) in bases {
                sub.insert_mark2(*g, &lookup.class, anchor(a));
            }
            Some(builder.add_lookup(PendingLookup::new(vec![sub], flags, filter)))
        }
        GeneratedRules::MarkToLigature { .. } => {
            let parts: Vec<_> = run
                .iter()
                .filter_map(|l| match &l.rules {
                    GeneratedRules::MarkToLigature { marks, ligatures } if !marks.is_empty() && !ligatures.is_empty() => {
                        Some((l.class.as_str(), marks, ligatures))
                    }
                    _ => None,
                })
                .collect();
            if parts.is_empty() {
                return None;
            }
            let mut sub = MarkToLigBuilder::default();
            for (class, marks, _) in &parts {
                for (g, a) in marks.iter() {
                    let _ = sub.insert_mark(*g, class, anchor(a));
                }
            }
            for (class, _, ligatures) in &parts {
                for (g, components) in ligatures.iter() {
                    sub.insert_ligature(*g, class, components.iter().map(|c| c.as_ref().map(anchor)).collect());
                }
            }
            Some(builder.add_lookup(PendingLookup::new(vec![sub], flags, filter)))
        }
        GeneratedRules::Cursive { glyphs } => {
            let mut sub = CursivePosBuilder::default();
            for (g, entry, exit) in glyphs {
                sub.insert(*g, entry.as_ref().map(anchor), exit.as_ref().map(anchor));
            }
            (!sub.is_empty()).then(|| builder.add_lookup(PendingLookup::new(vec![sub], flags, filter)))
        }
        GeneratedRules::Context { rules } => {
            let ids = crate::contexts::add(builder, rules, flags, filter.as_ref(), &value);
            contexts.extend(ids.iter().copied());
            ids.last().copied()
        }
    }
}

fn value(v: &Value, axes: &[Tag]) -> ValueRecordBuilder {
    let mut r = ValueRecordBuilder::new();
    if let Some(m) = &v.x_placement {
        r = r.with_x_placement(m.default);
        if let Some(d) = deltas(m, axes) {
            r = r.with_x_placement_device(d);
        }
    }
    if let Some(m) = &v.y_placement {
        r = r.with_y_placement(m.default);
        if let Some(d) = deltas(m, axes) {
            r = r.with_y_placement_device(d);
        }
    }
    if let Some(m) = &v.x_advance {
        r = r.with_x_advance(m.default);
        if let Some(d) = deltas(m, axes) {
            r = r.with_x_advance_device(d);
        }
    }
    if let Some(m) = &v.y_advance {
        r = r.with_y_advance(m.default);
        if let Some(d) = deltas(m, axes) {
            r = r.with_y_advance_device(d);
        }
    }
    r
}

fn anchor(a: &Anchor, axes: &[Tag]) -> AnchorBuilder {
    let mut b = AnchorBuilder::new(a.x.default, a.y.default);
    if let Some(d) = deltas(&a.x, axes) {
        b = b.with_x_device(d);
    }
    if let Some(d) = deltas(&a.y, axes) {
        b = b.with_y_device(d);
    }
    b
}

/// `m`'s deltas with full regions over `axes` (axes a region does not list are unconstrained),
/// for fea-rs to add to the font's variation store; `None` for a value without deltas.
pub(crate) fn deltas(m: &Metric, axes: &[Tag]) -> Option<DeviceOrDeltas> {
    if !m.is_variable() {
        return None;
    }
    let f2 = |v: f64| F2Dot14::from_f32(v as f32);
    let deltas = m
        .deltas
        .iter()
        .map(|(region, delta)| {
            let coords = axes
                .iter()
                .map(|tag| match region.0.iter().find(|a| a.axis == *tag) {
                    Some(a) => RegionAxisCoordinates::new(f2(a.start), f2(a.peak), f2(a.end)),
                    None => RegionAxisCoordinates::new(F2Dot14::ZERO, F2Dot14::ZERO, F2Dot14::ZERO),
                })
                .collect();
            (VariationRegion::new(coords), *delta)
        })
        .collect();
    Some(DeviceOrDeltas::Deltas(deltas))
}
