//! A designspace's substitution rules as `GSUB` feature variations. Ports `addFeatureVariations`,
//! `addFeatureVariationsRaw`, `buildSubstitutionLookups` and `sortFeatureList` of fontTools'
//! `varLib.featureVars` (MIT License).
//!
//! The rules come overlaid, so that no two records hold at one place. Each distinct set of
//! substitutions becomes one lookup: before every other lookup when the only feature is `rvrn`,
//! which shapers run first, else after them. Going first moves every lookup index up: in the
//! features, in the contextual lookups and in `JSTF`. A feature the font has keeps its own lookups
//! beside the rules'; one it lacks is added to every language system.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use glyphcraft_compile::var::VarAxes;
use read_fonts::{FontData, FontRead};
use write_fonts::from_obj::ToOwnedTable;
use write_fonts::tables::gsub::{Gsub, SubstitutionLookup, SubstitutionLookupList};
use write_fonts::tables::layout::{
    Condition, ConditionFormat1, ConditionSet, Feature, FeatureList, FeatureRecord, FeatureTableSubstitution, FeatureTableSubstitutionRecord,
    FeatureVariationRecord, FeatureVariations, LangSys, Lookup, LookupFlag, Script, ScriptList, ScriptRecord,
};
use write_fonts::types::{F2Dot14, Tag as OtTag};

use super::glyphs::MasterGlyphs;
use super::{GSUB, bad, dump, listed};
use crate::merge::layout::{shift_nested, single_subst};
use crate::reorder::shift_jstf_gsub;
use crate::sfnt::{SfntFont, Tag};
use crate::{Result, TablesError};

/// Its lists name `GSUB` lookups by their index.
const JSTF: Tag = *b"JSTF";
/// Most records: one designspace's overlaid rules.
const MAX_RECORDS: usize = 65_535;
/// The value of a language system without a required feature.
const NO_FEATURE: u16 = 0xFFFF;

/// Where a set of substitutions holds, and what they are.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RuleRecord {
    /// `(axis, minimum, maximum)`: an index into the plan's axes and a normalized range, both ends
    /// included; all must hold.
    pub conditions: Vec<(usize, f64, f64)>,
    /// Lists of (glyph, replacement) names, each applied as one lookup.
    pub substitutions: Vec<Vec<(String, String)>>,
}

fn index(v: usize, what: &'static str) -> Result<u16> {
    u16::try_from(v).map_err(|_| TablesError::TooLarge { what, limit: usize::from(u16::MAX) })
}

/// Adds `records` to the `GSUB` of `font` under `features` (sorted, without repeats); `default` holds
/// the glyphs of the default master, which `font` was copied from.
pub(super) fn add(font: &mut SfntFont, records: &[RuleRecord], features: &[OtTag], axes: &VarAxes, default: &MasterGlyphs) -> Result<()> {
    if records.len() > MAX_RECORDS {
        return Err(TablesError::TooLarge { what: "the number of feature variation records", limit: MAX_RECORDS });
    }
    // Each record's lists by glyph name; the later of two replacements of one glyph wins.
    let lists: Vec<Vec<BTreeMap<&str, &str>>> = records
        .iter()
        .map(|r| {
            let lists = r.substitutions.iter().filter(|l| !l.is_empty());
            lists.map(|l| l.iter().map(|(from, to)| (from.as_str(), to.as_str())).collect()).collect()
        })
        .collect();
    // One lookup per distinct list, in the order of the names.
    let distinct: BTreeSet<&BTreeMap<&str, &str>> = lists.iter().flatten().collect();
    let maps = glyph_maps(&distinct, default)?;
    let mut gsub = match font.get(GSUB) {
        Some(data) => {
            crate::layout_budget::check_gsub(data)?;
            let table: Gsub = read_fonts::tables::gsub::Gsub::read(FontData::new(data))
                .map_err(|e| bad(format!("the 'GSUB' table cannot be read: {e}")))?
                .to_owned_table();
            table
        }
        None => Gsub::new(ScriptList::new(Vec::new()), FeatureList::new(Vec::new()), SubstitutionLookupList::new(Vec::new())),
    };
    if gsub.feature_variations.as_ref().is_some_and(|v| !v.feature_variation_records.is_empty()) {
        return Err(TablesError::Unsupported("designspace rules for a default master whose 'GSUB' has feature variations".into()));
    }

    // The new lookups come first for `rvrn` alone, else last.
    let first = features == [OtTag::new(b"rvrn")];
    let existing = gsub.lookup_list.lookups.len();
    index(existing.saturating_add(maps.len()), "the lookup count")?;
    if first {
        let count = index(maps.len(), "the lookup count")?;
        for lookup in &mut gsub.lookup_list.lookups {
            shift_nested(lookup, existing, count)?;
        }
        for i in gsub.feature_list.feature_records.iter_mut().flat_map(|r| r.feature.lookup_list_indices.iter_mut()) {
            *i = i.checked_add(count).ok_or(TablesError::TooLarge { what: "the lookup count", limit: 65_535 })?;
        }
        if let Some(jstf) = font.get(JSTF) {
            let jstf = shift_jstf_gsub(jstf, count)?;
            font.insert(JSTF, jstf);
        }
    }
    let at = if first { 0 } else { existing };
    let made = maps.iter().map(|map| SubstitutionLookup::Single(Lookup::new(LookupFlag::empty(), vec![single_subst(map)])).into());
    drop(gsub.lookup_list.lookups.splice(at..at, made));
    let mut lookup_of: HashMap<&BTreeMap<&str, &str>, u16> = HashMap::with_capacity(distinct.len());
    for (i, list) in distinct.into_iter().enumerate() {
        lookup_of.insert(list, index(at.saturating_add(i), "the lookup count")?);
    }

    let indices = feature_indices(&mut gsub, features)?;
    let mut out = Vec::with_capacity(records.len());
    for (record, lists) in records.iter().zip(&lists) {
        let own: Vec<u16> = lists.iter().filter_map(|l| lookup_of.get(l).copied()).collect();
        let mut replaced = Vec::with_capacity(indices.len());
        for &i in &indices {
            let kept = gsub.feature_list.feature_records.get(usize::from(i)).map(|r| r.feature.lookup_list_indices.clone()).unwrap_or_default();
            let lookups = if first { [own.as_slice(), &kept].concat() } else { [kept.as_slice(), &own].concat() };
            replaced.push(FeatureTableSubstitutionRecord::new(i, Feature::new(None, lookups)));
        }
        out.push(FeatureVariationRecord::new(conditions(record, axes)?, Some(FeatureTableSubstitution::new(replaced))));
    }
    gsub.feature_variations = FeatureVariations::new(out).into();
    let bytes = dump(GSUB, &gsub)?;
    font.insert(GSUB, bytes);
    Ok(())
}

/// Each list of glyph names as glyph ids of the default master; refuses names it does not have.
fn glyph_maps(lists: &BTreeSet<&BTreeMap<&str, &str>>, default: &MasterGlyphs) -> Result<Vec<BTreeMap<u16, u16>>> {
    let mut ids: HashMap<&str, u16> = HashMap::with_capacity(default.glyphs.len());
    for g in 0..default.glyphs.len() {
        ids.entry(default.name(g)).or_insert(index(g, "the glyph count")?);
    }
    let mut missing: BTreeSet<String> = BTreeSet::new();
    let mut out = Vec::with_capacity(lists.len());
    for list in lists {
        let mut map = BTreeMap::new();
        for (from, to) in list.iter() {
            match (ids.get(from), ids.get(to)) {
                (Some(a), Some(b)) => {
                    map.insert(*a, *b);
                }
                (a, b) => {
                    missing.extend([(a, from), (b, to)].into_iter().filter(|(id, _)| id.is_none()).map(|(_, name)| format!("`{name}`")));
                }
            }
        }
        out.push(map);
    }
    if missing.is_empty() {
        return Ok(out);
    }
    let missing: Vec<String> = missing.into_iter().collect();
    Err(TablesError::BadOptions(format!("the designspace rules name glyphs the default master does not have: {}", listed(&missing))))
}

/// The indices of `features` in the feature list, after the ones it lacks are added, the list
/// sorted by tag again and every language system given the new ones.
fn feature_indices(gsub: &mut Gsub, features: &[OtTag]) -> Result<Vec<u16>> {
    if gsub.script_list.script_records.is_empty() {
        gsub.script_list.script_records.push(ScriptRecord::new(OtTag::new(b"DFLT"), Script::new(Some(LangSys::default()), Vec::new())));
    }
    let mut records = std::mem::take(&mut gsub.feature_list.feature_records);
    let existing = records.len();
    let lacking: Vec<OtTag> = features.iter().copied().filter(|t| !records.iter().any(|r| r.feature_tag == *t)).collect();
    records.extend(lacking.into_iter().map(|t| FeatureRecord::new(t, Feature::new(None, Vec::new()))));
    index(records.len(), "the feature count")?;
    if records.len() > existing {
        let mut order: Vec<(usize, FeatureRecord)> = records.into_iter().enumerate().collect();
        order.sort_by_key(|(_, r)| r.feature_tag);
        let mut moved = vec![0u16; order.len()];
        for (new, (old, _)) in order.iter().enumerate() {
            if let Some(slot) = moved.get_mut(*old) {
                *slot = index(new, "the feature count")?;
            }
        }
        records = order.into_iter().map(|(_, r)| r).collect();
        let added = moved.get(existing..).unwrap_or_default().to_vec();
        let new_index = |i: u16| {
            let i = moved.get(..existing).and_then(|m| m.get(usize::from(i))).copied();
            i.ok_or_else(|| bad("a language system of the 'GSUB' table points at a feature that does not exist"))
        };
        for script in &mut gsub.script_list.script_records {
            let script = &mut *script.script;
            // The feature variations need a language system to apply to.
            if script.default_lang_sys.as_ref().is_none() {
                script.default_lang_sys = LangSys::default().into();
            }
            let mut systems: Vec<&mut LangSys> = script.default_lang_sys.as_mut().into_iter().collect();
            systems.extend(script.lang_sys_records.iter_mut().map(|r| &mut *r.lang_sys));
            for system in systems {
                for i in &mut system.feature_indices {
                    *i = new_index(*i)?;
                }
                if system.required_feature_index != NO_FEATURE {
                    system.required_feature_index = new_index(system.required_feature_index)?;
                }
                system.feature_indices.extend_from_slice(&added);
            }
        }
    }
    let found = records.iter().enumerate().filter(|(_, r)| features.contains(&r.feature_tag)).map(|(i, _)| index(i, "the feature count")).collect();
    gsub.feature_list.feature_records = records;
    found
}

/// The record's ranges, by axis tag; `None` when it holds everywhere.
fn conditions(record: &RuleRecord, axes: &VarAxes) -> Result<Option<ConditionSet>> {
    let mut list: Vec<(OtTag, Condition)> = Vec::with_capacity(record.conditions.len());
    for &(axis, min, max) in &record.conditions {
        let tag =
            axes.axes.get(axis).map(|a| a.tag).ok_or_else(|| bad(format!("a designspace rule names axis {axis}, which the font does not have")))?;
        if !(-1.0 <= min && min <= max && max <= 1.0) {
            return Err(bad(format!("a designspace rule has the range {min} to {max} on the axis `{tag}`")));
        }
        list.push((tag, ConditionFormat1::new(index(axis, "the axis count")?, F2Dot14::from_f64(min), F2Dot14::from_f64(max)).into()));
    }
    list.sort_by_key(|(tag, _)| *tag);
    Ok((!list.is_empty()).then(|| ConditionSet::new(list.into_iter().map(|(_, c)| c).collect())))
}
