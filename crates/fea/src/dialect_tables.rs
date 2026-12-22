//! What the tables fea-rs builds from the code `dialect.rs` wrote still need: the languages behind
//! the stand-in tags, the lookups languages take over, the features of the `variation` blocks, the
//! scripts that only conditions name, in-line alternates, and extension lookups.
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

/// A script that only conditions give lookups is not in a static font where none of them holds, and
/// a shaper takes the default script there, `latn` without one. A variable font lists its scripts
/// once, so such a script gets the features of that one, with their lookups where no condition gives
/// it any of its own, and its own where one does.
fn fall_back(built: &mut BTreeMap<Key, Built>, room: &mut usize) -> Result<(), String> {
    let dflt = Tag::new(b"dflt");
    let outside: BTreeSet<Tag> = built.iter().filter(|(_, b)| !b.lookups.is_empty()).map(|(key, _)| key.2).collect();
    let only: BTreeSet<Tag> =
        built.iter().filter(|(key, b)| !outside.contains(&key.2) && b.conditional.values().any(|l| !l.is_empty())).map(|(key, _)| key.2).collect();
    let Some(source) = [DFLT_SCRIPT, Tag::new(b"latn")].into_iter().find(|s| outside.contains(s)) else { return Ok(()) };
    let mut charge = |size: usize| -> Result<(), String> {
        *room = room.checked_sub(size).ok_or("its language systems share too many lookups")?;
        Ok(())
    };
    for script in only {
        let mut own = OfScript::new();
        let mut from = OfScript::new();
        for (&(tag, language, of), found) in built.iter() {
            if of == script {
                own.entry(language).or_default().insert(tag, found.clone());
            } else if of == source {
                from.entry(language).or_default().insert(tag, found.clone());
            }
        }
        built.retain(|key, _| key.2 != script);
        // The records under which the script has lookups of its own.
        let there: BTreeSet<usize> =
            own.values().flat_map(BTreeMap::values).flat_map(|b| b.conditional.iter().filter(|(_, l)| !l.is_empty()).map(|(n, _)| *n)).collect();
        let none = BTreeMap::new();
        let languages: BTreeSet<Tag> = own.keys().chain(from.keys()).copied().collect();
        for language in languages {
            let fallback = from.get(&language).or_else(|| from.get(&dflt)).unwrap_or(&none);
            let named = own.get(&language).unwrap_or(&none);
            let default = own.get(&dflt).unwrap_or(&none);
            let tags: BTreeSet<Tag> = fallback.keys().chain(named.keys()).chain(default.keys()).copied().collect();
            let records: BTreeSet<usize> = there.iter().copied().chain(fallback.values().flat_map(|b| b.conditional.keys().copied())).collect();
            // Whether the language has rules of its own under each record, or takes the default ones.
            charge(records.len().saturating_mul(named.len().saturating_add(1)))?;
            let has: BTreeSet<usize> = records.iter().copied().filter(|n| named.values().any(|b| !b.under(*n).is_empty())).collect();
            let mut required = 0usize;
            for tag in tags {
                let other = fallback.get(&tag);
                let lookups = other.map_or_else(Vec::new, |b| b.lookups.clone());
                let mut conditional = BTreeMap::new();
                for &n in &records {
                    let value = if there.contains(&n) {
                        let rules = if has.contains(&n) { named } else { default };
                        rules.get(&tag).map_or(&[][..], |b| b.under(n))
                    } else {
                        other.map_or(&[][..], |b| b.under(n))
                    };
                    charge(value.len().saturating_add(1))?;
                    if value != lookups.as_slice() {
                        conditional.insert(n, value.to_vec());
                    }
                }
                if lookups.is_empty() && conditional.is_empty() {
                    continue;
                }
                let is_required = [other, named.get(&tag), default.get(&tag)].into_iter().flatten().any(|b| b.required);
                required = required.saturating_add(usize::from(is_required));
                if required > 1 {
                    return Err(format!("the script `{script}`, which only conditions name, would have two required features"));
                }
                built.insert((tag, language, script), Built { lookups, required: is_required, conditional });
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
    /// `variable` when the conditions of the table stay in it.
    pub(crate) fn finish_gsub(&self, table: &mut Option<Gsub>, variable: bool) -> Result<(), String> {
        let Some(gsub) = table.as_mut() else { return Ok(()) };
        if self.alternates {
            gsub.lookup_list.lookups.iter_mut().try_for_each(|lookup| alternates(lookup))?;
        }
        let unused = self.name_languages(&mut gsub.script_list, &mut gsub.feature_list, gsub.feature_variations.as_mut(), variable)?;
        trim(&mut gsub.lookup_list.lookups, &unused);
        if gsub.lookup_list.lookups.is_empty() && gsub.feature_list.feature_records.is_empty() {
            *table = None;
        }
        Ok(())
    }

    /// [`Self::finish_gsub`] for `GPOS`.
    pub(crate) fn finish_gpos(&self, table: &mut Option<Gpos>, variable: bool) -> Result<(), String> {
        let Some(gpos) = table.as_mut() else { return Ok(()) };
        let unused = self.name_languages(&mut gpos.script_list, &mut gpos.feature_list, gpos.feature_variations.as_mut(), variable)?;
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

    /// Gives the lookups of each stand-in tag to its languages, and those of each tag of [`Self::own`]
    /// to its feature, beside those they have. Returns the lookups that kept language systems apart,
    /// which no feature has any more.
    fn name_languages(
        &self,
        scripts: &mut ScriptList,
        features: &mut FeatureList,
        variations: Option<&mut FeatureVariations>,
        variable: bool,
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

        let mut built: BTreeMap<Key, Built> = BTreeMap::new();
        for (key, found) in keys {
            let touched: BTreeSet<usize> = found.from.iter().filter_map(|old| varied.get(old)).flat_map(|at| at.keys().copied()).collect();
            let mut conditional = BTreeMap::new();
            for n in touched {
                let mut lists: Vec<&Vec<u16>> = Vec::with_capacity(found.from.len());
                for old in &found.from {
                    let there = varied.get(old).and_then(|at| at.get(&n));
                    lists.extend(there.or_else(|| before.get(usize::from(*old)).map(|r| &r.feature.lookup_list_indices)));
                }
                let size = lists.iter().fold(lists.len(), |size, list| size.saturating_add(list.len()));
                room = room.checked_sub(size).ok_or("its language systems share too many lookups")?;
                conditional.insert(n, union(lists.into_iter().flatten().filter(|lookup| !apart.contains(*lookup))));
            }
            built.insert(key, Built { lookups: found.lookups, required: found.required, conditional });
        }
        if variable {
            fall_back(&mut built, &mut room)?;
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
