//! What the tables fea-rs builds from the code `dialect.rs` wrote still need: the languages behind
//! the stand-in tags, the lookups languages take over, the features of the `variation` blocks, the
//! scripts and languages that only conditions name, in-line alternates, and extension lookups.
//!
//! The order in which features are numbered and the extension subtables follow fea-rs's
//! `src/compile/lookups.rs` (MIT OR Apache-2.0).

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use fea_rs::compile::Compilation;
use write_fonts_052::tables::gpos::{self, Gpos, PositionLookup};
use write_fonts_052::tables::gsub::{self, AlternateSet, AlternateSubstFormat1, Gsub, MultipleSubstFormat1, SubstitutionLookup};
use write_fonts_052::tables::layout::{
    Feature, FeatureList, FeatureRecord, FeatureTableSubstitutionRecord, FeatureVariationRecord, FeatureVariations, LangSys, LangSysRecord, Lookup,
    Script, ScriptList, ScriptRecord,
};

use crate::debug::Raw;
use crate::dialect::Dialect;
use crate::overlap::{Block, Region, contains, region};
use crate::resolve::Loaded;
use crate::{GlyphId16, Tag};

const DFLT_SCRIPT: Tag = Tag::new(b"DFLT");

/// The index of a language system without a required feature.
const NO_FEATURE: u16 = u16::MAX;

/// A feature of a language system as fea-rs orders them: feature, language, script.
type Key = (Tag, Tag, Tag);

/// The lookups a feature has under the conditions of feature variation records, by the number of the
/// record.
type Conditional = Vec<(usize, Vec<u16>)>;

/// The most lookups listed for the language systems that share a statement: each list is written out
/// for each of them.
const MAX_LISTED: usize = 1 << 24;

/// The most regions of conditions looked at to find the records under which languages are named.
const MAX_LOOKED_AT: usize = 1 << 24;

/// What a [`Key`] has: lists of lookups, in any order and with repeats until all are there.
#[derive(Default)]
struct Registered {
    lookups: Vec<u16>,
    required: bool,
    /// The records of the feature list it was made from.
    from: Vec<u16>,
    added: bool,
}

impl Registered {
    fn add(&mut self, other: &Registered, room: &mut usize) -> Result<(), String> {
        let size = other.lookups.len().saturating_add(other.from.len());
        *room = room.checked_sub(size).ok_or("its language systems share too many lookups")?;
        self.lookups.extend(&other.lookups);
        self.required |= other.required;
        self.from.extend(&other.from);
        self.added = true;
        Ok(())
    }

    /// Puts what was added in order, each once.
    fn settle(&mut self) {
        if self.added {
            for list in [&mut self.lookups, &mut self.from] {
                list.sort_unstable();
                list.dedup();
            }
        }
    }
}

/// A feature of a language system: its lookups, and those under the records that change them.
#[derive(Clone)]
struct Built {
    lookups: Vec<u16>,
    required: bool,
    conditional: BTreeMap<usize, Vec<u16>>,
}

impl Built {
    /// The lookups under record `n`.
    fn under(&self, n: usize) -> &[u16] {
        self.conditional.get(&n).unwrap_or(&self.lookups)
    }
}

/// The features of one script, by language and feature.
type OfScript = BTreeMap<Tag, BTreeMap<Tag, Built>>;

/// The scripts and languages of a static font of the code. The generated substitutions, which every
/// language system has, are not counted.
#[derive(Default)]
struct Ruled {
    /// Those with rules at every location, and those the `variation` blocks of the code name, which
    /// a static font lists without lookups where the block does not hold.
    everywhere: BTreeSet<(Tag, Tag)>,
    /// By the number of the record, those that features with [`crate::ConditionBlock`]s have rules
    /// for there: the static font has them only where the conditions hold.
    under: BTreeSet<(usize, Tag, Tag)>,
}

impl Ruled {
    /// Whether the static font has `script` under record `n`, or where no record holds.
    fn script(&self, n: Option<usize>, script: Tag) -> bool {
        let least = Tag::new(&[0; 4]);
        self.everywhere.range((script, least)..).next().is_some_and(|(found, _)| *found == script)
            || n.is_some_and(|n| self.under.range((n, script, least)..).next().is_some_and(|(at, found, _)| (*at, *found) == (n, script)))
    }

    fn language(&self, n: Option<usize>, script: Tag, language: Tag) -> bool {
        self.everywhere.contains(&(script, language)) || n.is_some_and(|n| self.under.contains(&(n, script, language)))
    }
}

/// A script that only conditions give lookups is not in a static font where none of them holds, and
/// a shaper takes the default script there, `latn` without one. A variable font lists its scripts
/// once, so each language of such a script gets, where no condition holds and under each record, the
/// features a shaper finds for it in the static font there. So does a language that only conditions
/// give lookups, under a script that has some everywhere: a shaper takes the script's default language.
/// Conditions here are [`crate::ConditionBlock`]s ([`Ruled::under`]).
fn fall_back(built: &mut BTreeMap<Key, Built>, ruled: &Ruled, room: &mut usize) -> Result<(), String> {
    let dflt = Tag::new(b"dflt");
    let only: BTreeSet<Tag> =
        built.iter().filter(|(key, b)| !ruled.script(None, key.2) && b.conditional.values().any(|l| !l.is_empty())).map(|(key, _)| key.2).collect();
    let mut languages: BTreeMap<Tag, BTreeSet<Tag>> = BTreeMap::new();
    for (_, script, language) in &ruled.under {
        if *language != dflt && !only.contains(script) && !ruled.everywhere.contains(&(*script, *language)) {
            languages.entry(*script).or_default().insert(*language);
        }
    }
    if (only.is_empty() && languages.is_empty()) || ruled.under.is_empty() {
        return Ok(());
    }
    let mut charge = |size: usize| -> Result<(), String> {
        *room = room.checked_sub(size).ok_or("its language systems share too many lookups")?;
        Ok(())
    };
    let mut scripts: BTreeMap<Tag, OfScript> = BTreeMap::new();
    for (&(tag, language, script), found) in built.iter() {
        let default = !only.is_empty() && (script == DFLT_SCRIPT || script == Tag::new(b"latn"));
        if default || only.contains(&script) || languages.contains_key(&script) {
            charge(found.conditional.values().fold(found.lookups.len(), |size, list| size.saturating_add(list.len())))?;
            scripts.entry(script).or_default().entry(language).or_default().insert(tag, found.clone());
        }
    }
    // Each script with where a shaper looks for it, in order, and the languages to settle; `None` for all.
    let whole = only.into_iter().map(|script| (script, vec![script, DFLT_SCRIPT, Tag::new(b"latn")], None));
    let some = languages.into_iter().map(|(script, languages)| (script, vec![script], Some(languages)));
    for (script, searched, languages) in whole.chain(some) {
        let mut places: Vec<(Tag, &OfScript)> = Vec::with_capacity(searched.len());
        for place in searched {
            if let Some(found) = scripts.get(&place).filter(|_| places.iter().all(|(known, _)| *known != place)) {
                places.push((place, found));
            }
        }
        let whole = languages.is_none();
        let languages: BTreeSet<Tag> = languages.unwrap_or_else(|| places.iter().flat_map(|(_, of)| of.keys().copied()).collect());
        let records: BTreeSet<usize> =
            places.iter().flat_map(|(_, of)| of.values()).flat_map(BTreeMap::values).flat_map(|b| b.conditional.keys().copied()).collect();
        for language in languages {
            charge(records.len().saturating_add(1))?;
            // The features of the language there. Without rules of the code only generated ones are left.
            let system = |n: Option<usize>| match places.iter().find(|(place, _)| ruled.script(n, *place)) {
                Some((place, of)) => of.get(if ruled.language(n, *place, language) { &language } else { &dflt }),
                None => places.first().and_then(|(_, of)| of.get(&language).or_else(|| of.get(&dflt))),
            };
            let outside = system(None);
            let under: Vec<(usize, Option<&BTreeMap<Tag, Built>>)> = records.iter().map(|n| (*n, system(Some(*n)))).collect();
            let tags: BTreeSet<Tag> = places
                .iter()
                .flat_map(|(_, of)| [of.get(&language), of.get(&dflt)])
                .flatten()
                .flat_map(|features| features.keys().copied())
                .collect();
            let mut required = 0usize;
            for tag in tags {
                let plain = outside.and_then(|features| features.get(&tag));
                let lookups = plain.map_or_else(Vec::new, |b| b.lookups.clone());
                charge(lookups.len())?;
                let mut is_required = plain.is_some_and(|b| b.required) && !lookups.is_empty();
                let mut conditional = BTreeMap::new();
                for (n, features) in &under {
                    let found = features.and_then(|features| features.get(&tag));
                    let value = found.map_or(&[][..], |b| b.under(*n));
                    charge(value.len().saturating_add(1))?;
                    is_required |= found.is_some_and(|b| b.required) && !value.is_empty();
                    if value != lookups.as_slice() {
                        conditional.insert(*n, value.to_vec());
                    }
                }
                let key = (tag, language, script);
                if lookups.is_empty() && conditional.is_empty() {
                    // A feature that never had lookups, such as `size`, stays.
                    if built.get(&key).is_some_and(|b| !b.lookups.is_empty() || !b.conditional.is_empty()) {
                        built.remove(&key);
                    }
                    continue;
                }
                required = required.saturating_add(usize::from(is_required));
                if required > 1 {
                    let named = if whole { format!("script `{script}`") } else { format!("language `{language}` of the script `{script}`") };
                    return Err(format!("the {named}, which only conditions name, would have two required features"));
                }
                built.insert(key, Built { lookups, required: is_required, conditional });
            }
        }
    }
    Ok(())
}

/// `lookups` in order, each once: a shaper applies them in the order of the lookup list.
fn union<'a>(lookups: impl IntoIterator<Item = &'a u16>) -> Vec<u16> {
    lookups.into_iter().copied().collect::<BTreeSet<_>>().into_iter().collect()
}

/// Takes the lookups at the indexes `unused` from the end of a lookup list, up to the first other one.
fn trim<T>(lookups: &mut Vec<T>, unused: &BTreeSet<u16>) {
    while lookups.len().checked_sub(1).and_then(|last| u16::try_from(last).ok()).is_some_and(|last| unused.contains(&last)) {
        lookups.pop();
    }
}

impl Dialect {
    /// `None` is left where nothing but lookups made here was in the table.
    /// `variable` when the conditions of the table stay in it, with the `blocks` they were made of.
    pub(crate) fn finish_gsub(&self, table: &mut Option<Gsub>, variable: bool, blocks: &[Block]) -> Result<(), String> {
        let Some(gsub) = table.as_mut() else { return Ok(()) };
        if self.alternates {
            gsub.lookup_list.lookups.iter_mut().try_for_each(|lookup| alternates(lookup))?;
        }
        let unused = self.name_languages(&mut gsub.script_list, &mut gsub.feature_list, gsub.feature_variations.as_mut(), variable, blocks)?;
        trim(&mut gsub.lookup_list.lookups, &unused);
        if gsub.lookup_list.lookups.is_empty() && gsub.feature_list.feature_records.is_empty() {
            *table = None;
        }
        Ok(())
    }

    /// [`Self::finish_gsub`] for `GPOS`.
    pub(crate) fn finish_gpos(&self, table: &mut Option<Gpos>, variable: bool, blocks: &[Block]) -> Result<(), String> {
        let Some(gpos) = table.as_mut() else { return Ok(()) };
        let unused = self.name_languages(&mut gpos.script_list, &mut gpos.feature_list, gpos.feature_variations.as_mut(), variable, blocks)?;
        trim(&mut gpos.lookup_list.lookups, &unused);
        if gpos.lookup_list.lookups.is_empty() && gpos.feature_list.feature_records.is_empty() {
            *table = None;
        }
        Ok(())
    }

    /// Whether a lookup of this name only keeps language systems apart.
    pub(crate) fn is_apart(&self, name: &str) -> bool {
        self.apart.as_ref().is_some_and(|apart| name.starts_with(apart.as_str()))
    }

    /// Whether `language` is a tag that stands in for others.
    pub(crate) fn is_stand_in(&self, language: Tag) -> bool {
        self.languages.contains_key(&language) || self.bases.contains(&language)
    }

    /// The features of languages that the code names only under conditions, each with the numbers of the
    /// records where they hold. Left out, and so in the font everywhere, are a language that is
    /// declared, as it has the feature's first rules anyway, and one named under a condition without
    /// a record of its own, which has no rules of this table.
    fn named_by_conditions(&self, blocks: &[Block], records: &[&mut FeatureVariationRecord]) -> Result<BTreeMap<Key, BTreeSet<usize>>, String> {
        let mut out: BTreeMap<Key, BTreeSet<usize>> = BTreeMap::new();
        if blocks.iter().all(|block| block.languages.is_empty()) {
            return Ok(out);
        }
        let mut room = MAX_LOOKED_AT;
        let mut charge = |size: usize| -> Result<(), String> {
            room = room.checked_sub(size).ok_or("its conditions name languages in too many regions")?;
            Ok(())
        };
        let regions: Vec<Region> = records.iter().map(|record| region(record.condition_set.as_ref())).collect();
        let mut left: BTreeSet<Key> = BTreeSet::new();
        for block in blocks.iter().filter(|block| !block.languages.is_empty()) {
            // Of each record in the block's regions the first of them, whose rules it has.
            let mut first: Vec<(usize, usize)> = Vec::new();
            let mut own: BTreeSet<usize> = BTreeSet::new();
            for (n, record) in regions.iter().enumerate() {
                let found = block.regions.iter().enumerate().find(|(_, of_block)| contains(of_block, record));
                charge(found.map_or(block.regions.len(), |(at, _)| at).saturating_add(1))?;
                let Some((at, of_block)) = found else { continue };
                first.push((n, at));
                if of_block == record {
                    own.insert(at);
                }
            }
            for (script, language, named) in &block.languages {
                let script = script.or(self.first_script).unwrap_or(DFLT_SCRIPT);
                let key = (block.feature, *language, script);
                if self.declared.contains(&(script, *language)) || named.is_empty() || !named.is_subset(&own) {
                    left.insert(key);
                    continue;
                }
                charge(first.len())?;
                out.entry(key).or_default().extend(first.iter().filter(|(_, at)| named.contains(at)).map(|(n, _)| *n));
            }
        }
        out.retain(|key, _| !left.contains(key));
        Ok(out)
    }

    /// Gives the lookups of each stand-in tag to its languages, and those of each tag of [`Self::own`]
    /// to its feature, beside those they have. Returns the lookups that kept language systems apart,
    /// which no feature has any more.
    fn name_languages(
        &self,
        scripts: &mut ScriptList,
        features: &mut FeatureList,
        variations: Option<&mut FeatureVariations>,
        variable: bool,
        blocks: &[Block],
    ) -> Result<BTreeSet<u16>, String> {
        if self.languages.is_empty() && self.bases.is_empty() && self.own.is_empty() {
            return Ok(BTreeSet::new());
        }
        let mut room = MAX_LISTED;
        let dflt = Tag::new(b"dflt");
        let before = std::mem::take(&mut features.feature_records);
        let own = before.iter().filter(|record| self.own.contains_key(&record.feature_tag));
        let apart: BTreeSet<u16> = own.flat_map(|record| record.feature.lookup_list_indices.iter().copied()).collect();
        // Of each old feature, its lookups in the feature variation records that name it.
        let mut varied: HashMap<u16, BTreeMap<usize, Vec<u16>>> = HashMap::new();
        let mut conditions: Vec<&mut FeatureVariationRecord> = variations.into_iter().flat_map(|v| &mut v.feature_variation_records).collect();
        for (n, record) in conditions.iter_mut().enumerate() {
            let Some(table) = record.feature_table_substitution.as_mut() else { continue };
            for old in std::mem::take(&mut table.substitutions) {
                varied.entry(old.feature_index).or_default().insert(n, old.alternate_feature.lookup_list_indices.clone());
            }
        }
        let mut keys: BTreeMap<Key, Registered> = BTreeMap::new();
        for record in &scripts.script_records {
            let script = &record.script;
            let default = script.default_lang_sys.as_ref().map(|system| (dflt, system)).into_iter();
            for (language, system) in default.chain(script.lang_sys_records.iter().map(|r| (r.lang_sys_tag, &*r.lang_sys))) {
                let required = Some(system.required_feature_index).filter(|i| *i != NO_FEATURE);
                for (index, required) in required.map(|i| (i, true)).into_iter().chain(system.feature_indices.iter().map(|i| (*i, false))) {
                    let Some(feature) = before.get(usize::from(index)) else { continue };
                    let (tag, lookups) = match self.own.get(&feature.feature_tag) {
                        // A language system that no condition gives anything has only the lookups made here.
                        Some(_) if !varied.contains_key(&index) => continue,
                        Some(tag) => (*tag, Vec::new()),
                        None => {
                            let all = &feature.feature.lookup_list_indices;
                            let kept: Vec<u16> = all.iter().copied().filter(|lookup| !apart.contains(lookup)).collect();
                            // A record that is there for the feature's names only.
                            if kept.is_empty() && !all.is_empty() && !varied.contains_key(&index) {
                                continue;
                            }
                            (feature.feature_tag, kept)
                        }
                    };
                    let found = Registered { lookups, required, from: vec![index], added: false };
                    match keys.entry((tag, language, record.script_tag)) {
                        Entry::Vacant(entry) => {
                            entry.insert(found);
                        }
                        Entry::Occupied(mut entry) => entry.get_mut().add(&found, &mut room)?,
                    }
                }
            }
        }
        let stand_in_tags: BTreeSet<Tag> = self.languages.keys().chain(&self.bases).copied().collect();
        let (stand_ins, mut keys): (BTreeMap<Key, Registered>, BTreeMap<Key, Registered>) =
            keys.into_iter().partition(|((_, language, _), _)| stand_in_tags.contains(language));
        for ((feature, tag, script), found) in &stand_ins {
            for language in self.languages.get(tag).into_iter().flatten() {
                keys.entry((*feature, *language, *script)).or_default().add(found, &mut room)?;
            }
        }
        // Each once, though the language may be named again and again.
        for (feature, script, stand_in, language) in self.inherit.iter().collect::<BTreeSet<_>>() {
            if let Some(base) = stand_ins.get(&(*feature, *stand_in, *script)) {
                keys.entry((*feature, *language, *script)).or_default().add(base, &mut room)?;
            }
        }
        for key in &self.required {
            if let Some(found) = keys.get_mut(key) {
                found.required = true;
            }
        }
        keys.values_mut().for_each(Registered::settle);
        // All records of a feature have the same parameters.
        let mut named: HashMap<Tag, &FeatureRecord> = HashMap::new();
        for record in &before {
            named.entry(record.feature_tag).or_insert(record);
        }

        let made: BTreeSet<Tag> = self.generated.values().copied().collect();
        let of_code = |old: u16| before.get(usize::from(old)).is_some_and(|record| !made.contains(&record.feature_tag));
        let blocks: &[Block] = if variable { blocks } else { &[] };
        let by_conditions = self.named_by_conditions(blocks, &conditions)?;
        let with_conditions: BTreeSet<Tag> = blocks.iter().map(|block| block.feature).collect();
        let mut ruled = Ruled::default();
        let mut built: BTreeMap<Key, Built> = BTreeMap::new();
        for (key, mut found) in keys {
            let (tag, language, script) = key;
            // The records under which the code names the language, when that is only under conditions.
            let naming = by_conditions.get(&key);
            if naming.is_some() {
                found.lookups.clear();
            }
            if !found.lookups.is_empty() {
                ruled.everywhere.insert((script, language));
            }
            let mut touched: BTreeSet<usize> = found.from.iter().filter_map(|old| varied.get(old)).flat_map(|at| at.keys().copied()).collect();
            touched.extend(naming.into_iter().flatten());
            let mut conditional = BTreeMap::new();
            for n in touched {
                let mut lists: Vec<&Vec<u16>> = Vec::with_capacity(found.from.len());
                let named = naming.is_some_and(|naming| naming.contains(&n));
                for old in &found.from {
                    // The rules of other conditions are not for a language that these don't name.
                    if naming.is_some() && !named && of_code(*old) {
                        continue;
                    }
                    let there = varied.get(old).and_then(|at| at.get(&n));
                    let list = there.or_else(|| before.get(usize::from(*old)).map(|r| &r.feature.lookup_list_indices));
                    let counts = of_code(*old) && (there.is_some() || named);
                    if counts && list.is_some_and(|list| list.iter().any(|lookup| !apart.contains(lookup))) {
                        if with_conditions.contains(&tag) {
                            ruled.under.insert((n, script, language));
                        } else {
                            ruled.everywhere.insert((script, language));
                        }
                    }
                    lists.extend(list);
                }
                let size = lists.iter().fold(lists.len(), |size, list| size.saturating_add(list.len()));
                room = room.checked_sub(size).ok_or("its language systems share too many lookups")?;
                let lookups = union(lists.into_iter().flatten().filter(|lookup| !apart.contains(*lookup)));
                if naming.is_none() || !lookups.is_empty() {
                    conditional.insert(n, lookups);
                }
            }
            if naming.is_some() && conditional.is_empty() {
                continue;
            }
            built.insert(key, Built { lookups: found.lookups, required: found.required, conditional });
        }
        if variable {
            fall_back(&mut built, &ruled, &mut room)?;
        }

        // A record for each feature and its lookups in every condition, numbered as the keys come to them.
        let mut numbers: HashMap<(Tag, Vec<u16>, Conditional), u16> = HashMap::new();
        let mut systems: BTreeMap<Tag, BTreeMap<Tag, LangSys>> = BTreeMap::new();
        for ((tag, language, script), found) in built {
            let conditional: Conditional = found.conditional.into_iter().collect();
            let content = (tag, found.lookups, conditional);
            let number = match numbers.get(&content).copied() {
                Some(number) => number,
                None => {
                    let number = u16::try_from(features.feature_records.len()).ok().filter(|n| *n != NO_FEATURE);
                    let number = number.ok_or("its language systems have more than 65,535 features")?;
                    let (_, lookups, conditional) = &content;
                    let mut feature = Feature::new(None, lookups.clone());
                    if let Some(old) = named.get(&tag) {
                        feature.feature_params = old.feature.feature_params.clone();
                    }
                    features.feature_records.push(FeatureRecord::new(tag, feature));
                    for (n, lookups) in conditional {
                        if let Some(table) = conditions.get_mut(*n).and_then(|record| record.feature_table_substitution.as_mut()) {
                            table.substitutions.push(FeatureTableSubstitutionRecord::new(number, Feature::new(None, lookups.clone())));
                        }
                    }
                    numbers.insert(content, number);
                    number
                }
            };
            let system: &mut LangSys = systems.entry(script).or_default().entry(language).or_default();
            if found.required {
                system.required_feature_index = number;
            } else {
                system.feature_indices.push(number);
            }
        }
        scripts.script_records = systems
            .into_iter()
            .map(|(tag, languages)| {
                let mut script = Script::default();
                for (language, system) in languages {
                    if language == dflt {
                        script.default_lang_sys.set(system);
                    } else {
                        script.lang_sys_records.push(LangSysRecord::new(language, system));
                    }
                }
                ScriptRecord::new(tag, script)
            })
            .collect();
        Ok(apart)
    }

    /// Makes extension lookups of the lookups with `useExtension` and of the in-line lookups they
    /// call. `recorded` is what fea-rs says of the lookups it built from the code.
    pub(crate) fn extend(&self, c: &mut Compilation, recorded: &[Raw]) {
        let mut entries: Vec<&Raw> = recorded.iter().collect();
        entries.sort_by_key(|e| (e.gpos, e.index));
        // The in-line lookups of a contextual lookup follow it, at its place and without a name.
        let mut around: Option<&Raw> = None;
        for entry in entries {
            around = match &entry.name {
                Some(name) => self.extensions.contains(name).then_some(entry),
                None => around.filter(|named| named.gpos == entry.gpos && named.place == entry.place),
            };
            if around.is_none() {
                continue;
            }
            if entry.gpos {
                if let Some(lookup) = c.gpos.as_mut().and_then(|t| t.lookup_list.lookups.get_mut(entry.index)) {
                    let inner = std::mem::take(&mut **lookup);
                    lookup.set(gpos_extension(inner));
                }
            } else if let Some(lookup) = c.gsub.as_mut().and_then(|t| t.lookup_list.lookups.get_mut(entry.index)) {
                let inner = std::mem::take(&mut **lookup);
                lookup.set(gsub_extension(inner));
            }
        }
    }

    /// Whether [`Self::extend`] has something to do.
    pub(crate) fn extends(&self) -> bool {
        !self.extensions.is_empty()
    }

    /// The name of the lookup block a lookup is from, by the name fea-rs knows it under.
    pub(crate) fn lookup_name<'a>(&'a self, name: &'a str) -> &'a str {
        self.parts.get(name).map_or(name, String::as_str)
    }

    /// Reads what fea-rs recorded of the lookups, when [`Self::extend`] needs it.
    pub(crate) fn recorded(&self, c: &Compilation, files: &Loaded) -> Option<Vec<Raw>> {
        if self.extends() { crate::debug::recorded(c, files) } else { Some(Vec::new()) }
    }
}

/// Turns a one-to-many lookup that stands for alternates into one of alternates.
fn alternates(lookup: &mut SubstitutionLookup) -> Result<(), String> {
    let SubstitutionLookup::Multiple(multiple) = lookup else { return Ok(()) };
    // `by .notdef .notdef …`, which nobody writes.
    let stands_in = |glyphs: &[GlyphId16]| matches!(glyphs, [a, b, _, ..] if *a == GlyphId16::NOTDEF && *b == GlyphId16::NOTDEF);
    let sequences = || multiple.subtables.iter().flat_map(|t| &t.sequences).map(|s| s.substitute_glyph_ids.as_slice());
    if !sequences().any(stands_in) {
        return Ok(());
    }
    if !sequences().all(stands_in) {
        return Err("a contextual lookup has in-line rules with alternates (`from`) and in-line rules that make one glyph several; \
            put them into two lookups"
            .into());
    }
    let subtables = multiple.subtables.iter().map(|table| {
        let MultipleSubstFormat1 { coverage, sequences } = &**table;
        let sets = sequences.iter().map(|s| AlternateSet::new(s.substitute_glyph_ids.iter().skip(2).copied().collect())).collect();
        AlternateSubstFormat1::new((**coverage).clone(), sets)
    });
    let mut out = Lookup::new(multiple.lookup_flag, subtables.collect());
    out.mark_filtering_set = multiple.mark_filtering_set;
    *lookup = SubstitutionLookup::Alternate(out);
    Ok(())
}

/// `lookup` with each subtable made something else.
fn rewrap<T, U: Default>(lookup: Lookup<T>, make: impl Fn(T) -> U) -> Lookup<U> {
    let mut out = Lookup::new(lookup.lookup_flag, lookup.subtables.into_iter().map(|t| make(t.into_inner())).collect());
    out.mark_filtering_set = lookup.mark_filtering_set;
    out
}

fn gsub_extension(lookup: SubstitutionLookup) -> SubstitutionLookup {
    use gsub::{ExtensionSubstFormat1 as Extension, ExtensionSubtable as Subtable};
    SubstitutionLookup::Extension(match lookup {
        SubstitutionLookup::Single(l) => rewrap(l, |t| Subtable::Single(Extension::new(1, t))),
        SubstitutionLookup::Multiple(l) => rewrap(l, |t| Subtable::Multiple(Extension::new(2, t))),
        SubstitutionLookup::Alternate(l) => rewrap(l, |t| Subtable::Alternate(Extension::new(3, t))),
        SubstitutionLookup::Ligature(l) => rewrap(l, |t| Subtable::Ligature(Extension::new(4, t))),
        SubstitutionLookup::Contextual(l) => rewrap(l, |t| Subtable::Contextual(Extension::new(5, t))),
        SubstitutionLookup::ChainContextual(l) => rewrap(l, |t| Subtable::ChainContextual(Extension::new(6, t))),
        SubstitutionLookup::Reverse(l) => rewrap(l, |t| Subtable::Reverse(Extension::new(8, t))),
        SubstitutionLookup::Extension(l) => l,
    })
}

fn gpos_extension(lookup: PositionLookup) -> PositionLookup {
    use gpos::{ExtensionPosFormat1 as Extension, ExtensionSubtable as Subtable};
    PositionLookup::Extension(match lookup {
        PositionLookup::Single(l) => rewrap(l, |t| Subtable::Single(Extension::new(1, t))),
        PositionLookup::Pair(l) => rewrap(l, |t| Subtable::Pair(Extension::new(2, t))),
        PositionLookup::Cursive(l) => rewrap(l, |t| Subtable::Cursive(Extension::new(3, t))),
        PositionLookup::MarkToBase(l) => rewrap(l, |t| Subtable::MarkToBase(Extension::new(4, t))),
        PositionLookup::MarkToLig(l) => rewrap(l, |t| Subtable::MarkToLig(Extension::new(5, t))),
        PositionLookup::MarkToMark(l) => rewrap(l, |t| Subtable::MarkToMark(Extension::new(6, t))),
        PositionLookup::Contextual(l) => rewrap(l, |t| Subtable::Contextual(Extension::new(7, t))),
        PositionLookup::ChainContextual(l) => rewrap(l, |t| Subtable::ChainContextual(Extension::new(8, t))),
        PositionLookup::Extension(l) => l,
    })
}
