//! Pair kerning recovered from a compiled font's GPOS `kern` feature (`open.kerningMostlyPreserved`).
//!
//! The value a shaper gives every pair the feature's pair lookups cover is worked out first:
//! lookups apply in lookup-list order and their values add up; inside one lookup the first
//! subtable that applies to a pair decides it. A class subtable (format 2) applies to every pair
//! whose first glyph it covers, class 0 included; a glyph-pair subtable (format 1) only to the
//! pairs it lists. Extension lookups are read through. Contextual kerning is not read.
//!
//! The document then gets kerning that gives the same value for every covered pair, as
//! `kerning.getPair` reads it: each class becomes a kerning group named after its first glyph in
//! glyph order, class pairs become group pairs, and every covered pair whose value the group pairs
//! do not give is stored as a glyph pair. A glyph keeps the first class it is found in on each
//! side; a later class with other members is spelled out as glyph pairs. Feature records that
//! only right-to-left scripts use fill the right-to-left table, in logical order, as the GPOS
//! stores it. A lookup that records of both directions use (the kerning of punctuation, or one
//! lookup for every script) is shared out: a pair goes to the direction its glyphs are written in,
//! left to right when neither glyph has one, and to the other as well where that direction adds to
//! it by a lookup of its own. At export a glyph with right-to-left kerning has its groups read for
//! that direction, so a glyph both directions kern is in no group: its pairs are glyph pairs.
//!
//! The document has one value per pair and direction: when two feature records of one
//! direction give a pair different values, or one language of a script kerns by other lookups than
//! the script's default, the first record's value is taken and a warning says so, which keeps the
//! `kern` feature as code ([`crate::fea`]).
//!
//! Input is untrusted: at most [`MAX_KERN_PAIRS`] covered pairs are read, a class subtable with
//! more than [`MAX_CLASS_RECORDS`] class pairs is skipped, and all work is capped; each cut is a
//! warning, never a failure.
//!
//! A variable font's pair values may carry a `VariationIndex` device into `GDEF`'s item variation
//! store. [`read_at`] reads the kerning of one location: the default values plus those deltas at
//! its coordinates. The groups and the pairs that have a value are the same at every location
//! (a pair whose value is 0 is not kept), so the default's groups serve every master.

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use glyphcraft_features::{is_right_to_left, is_right_to_left_script};
use glyphcraft_model::{KernFirst, KernGroups, Kerning, MasterKerning};
use glyphcraft_spacing::kerning::{Direction, GroupSide, MAX_GROUP_NAME_LEN, Position, Side, check_group_name, facing};
use skrifa::MetadataProvider;
use skrifa::raw::tables::gpos::{Gpos, PairPos, PairPosFormat1, PairPosFormat2, PositionSubtables, ValueRecord};
use skrifa::raw::tables::layout::DeviceOrVariationIndex;
use skrifa::raw::tables::variations::{DeltaSetIndex, ItemVariationStore};
use skrifa::raw::types::{F2Dot14, GlyphId16, Tag};
use skrifa::raw::{FontRef, ReadError, TableProvider};

use crate::peaks::DeltaWork;

/// Most covered pairs read from one font.
pub const MAX_KERN_PAIRS: usize = 2_000_000;
/// Most class pairs (class-1 count × class-2 count) in a class subtable that is read.
pub const MAX_CLASS_RECORDS: usize = 1_000_000;
/// Most units of work (records, glyphs, offsets looked at) spent on one font's kerning.
pub(crate) const MAX_STEPS: usize = 16 * MAX_KERN_PAIRS;

/// The start of the warning that scripts or languages kern a pair differently.
pub(crate) const DIFFERS: &str = "scripts or languages kern differently";

/// The kerning read from a font.
#[derive(Default)]
pub(crate) struct Recovered {
    pub kerning: Kerning,
    /// Each glyph's kerning groups, by glyph id.
    pub groups: Vec<KernGroups>,
    /// The variation indices of the values, as (outer, inner), when read at a location.
    pub varied: BTreeSet<(u16, u16)>,
    /// The work left for deltas; when it is cut, some values are the default ones.
    pub deltas: DeltaWork,
    /// The units of work spent, of the [`MAX_STEPS`] one location gets.
    pub steps: usize,
}

/// Reads the `kern` feature's pair kerning into kerning for `master`. `names` are the glyph names
/// by glyph id. A font without that feature gives empty kerning and no warning.
pub(crate) fn read(font: &FontRef, names: &[String], master: &str, warnings: &mut Vec<String>) -> Recovered {
    read_at(font, names, master, &[], DeltaWork::default(), warnings)
}

/// [`read`] for the location `coords` (normalized, one per axis) of a variable font: pair values
/// with a variation index get their delta there, for as long as the work `deltas` lasts. Empty
/// `coords` give the default values.
pub(crate) fn read_at(
    font: &FontRef,
    names: &[String],
    master: &str,
    coords: &[F2Dot14],
    deltas: DeltaWork,
    warnings: &mut Vec<String>,
) -> Recovered {
    let Some((records, cache, mut reader)) = collect(font, names.len(), coords, deltas, warnings) else { return Recovered::default() };
    let sharing = Sharing::new(font, names, &records, &cache, &mut reader.budget);
    let mut read: Vec<(Direction, Vec<u16>, Values)> = Vec::new();
    for direction in [Direction::Ltr, Direction::Rtl] {
        let mine: Vec<&KernRecord> = records.iter().filter(|r| r.kerns(direction)).collect();
        if mine.is_empty() {
            continue;
        }
        let keeps = |li: u16, k: u32| sharing.keeps(direction, li, k);
        let effective = effective_values(&mine, &cache, keeps, &mut reader.budget, &mut reader.conflicts);
        read.push((direction, sharing.lookups(direction, &mine), effective));
    }
    let mut groups = Groups::new(names);
    if let [(first, lookups1, values1), (second, lookups2, values2)] = read.as_slice() {
        let ours = sharing.glyphs(*first, lookups1, values1, &cache, &mut reader.budget);
        let theirs = sharing.glyphs(*second, lookups2, values2, &cache, &mut reader.budget);
        groups.ungrouped = ours.intersection(&theirs).copied().collect();
    }
    let mut kerning = Kerning::default();
    for (direction, lookups, effective) in read {
        if direction == Direction::Rtl {
            groups.keep_names_apart();
        }
        let table = direction_table(direction, &lookups, effective, &cache, &sharing, &mut groups, names);
        if !table.is_empty() {
            direction.table_mut(&mut kerning).0.push(MasterKerning { master: master.to_string(), firsts: table });
        }
    }
    reader.warn(warnings);
    let steps = MAX_STEPS.saturating_sub(reader.budget.steps).saturating_add(names.len());
    let (varied, deltas) = reader.varied.map(|v| (v.used, v.deltas)).unwrap_or_default();
    Recovered { kerning, groups: groups.into_kern_groups(), varied, deltas, steps }
}

/// The `kern` feature records of the font and what each lookup they use gives, read with
/// `glyph_count` glyphs at `coords`. `None` when there is nothing to read, with a warning when
/// the reason is damage or size.
fn collect<'a>(
    font: &FontRef<'a>,
    glyph_count: usize,
    coords: &[F2Dot14],
    deltas: DeltaWork,
    warnings: &mut Vec<String>,
) -> Option<(Vec<KernRecord>, HashMap<u16, LookupPairs>, Reader<'a>)> {
    let gpos = font.gpos().ok()?;
    let mut reader = Reader::new(glyph_count);
    if !coords.is_empty() {
        let store = font.gdef().ok().and_then(|g| g.item_var_store()).and_then(Result::ok);
        reader.varied = store.map(|store| Varied { store, coords: coords.to_vec(), used: BTreeSet::new(), deltas });
    }
    let (records, by_language) = kern_records(&gpos, &mut reader.budget);
    reader.by_language = by_language;
    if records.is_empty() {
        if reader.budget.exhausted {
            warnings.push("the kerning feature was not read: its script and feature lists are too large".into());
        }
        return None;
    }
    let Ok(lookup_list) = gpos.lookup_list() else {
        warnings.push("the kerning lookups could not be read".into());
        return None;
    };
    let lookups = lookup_list.lookups();
    let mut cache: HashMap<u16, LookupPairs> = HashMap::new();
    for rec in &records {
        for &li in &rec.lookups {
            if reader.budget.exhausted {
                break;
            }
            if let Entry::Vacant(slot) = cache.entry(li) {
                let pairs = match lookups.get(usize::from(li)) {
                    Ok(lookup) => reader.lookup(&lookup),
                    Err(_) => {
                        reader.unreadable += 1;
                        LookupPairs::default()
                    }
                };
                slot.insert(pairs);
            }
        }
    }
    Some((records, cache, reader))
}

/// Glyph pairs for a legacy `kern` table, from a compiled font's GPOS pair kerning
/// (`tables.regenerateKern`).
#[derive(Debug, Default)]
pub struct LegacyPairs {
    /// (left glyph id, right glyph id) → value, in glyph-id order.
    pub pairs: BTreeMap<(u16, u16), i16>,
    /// Pairs left out because a glyph has no `cmap` entry.
    pub unencoded: usize,
    /// Pairs left out past the limit.
    pub over_limit: usize,
    /// Values outside the 16-bit range, written as the nearest 16-bit value.
    pub clamped: usize,
    pub warnings: Vec<String>,
}

/// The left-to-right `kern` feature value of every pair whose two glyphs some `cmap` subtable
/// maps, as a shaper applies the feature at the default location, for a format 0 `kern` table:
/// pairs whose value is 0 are left out, and past `limit` pairs the rest (in glyph-id order) too.
/// Fails only when `font` is not a font.
pub fn legacy_pairs(font: &[u8], limit: usize) -> Result<LegacyPairs, String> {
    let font = FontRef::new(font).map_err(|e| format!("the font cannot be read: {e}"))?;
    let glyph_count = font.maxp().map(|m| usize::from(m.num_glyphs())).map_err(|e| format!("the maxp table cannot be read: {e}"))?;
    let mut out = LegacyPairs::default();
    let Some((records, cache, mut reader)) = collect(&font, glyph_count, &[], DeltaWork::default(), &mut out.warnings) else { return Ok(out) };
    let ltr: Vec<&KernRecord> = records.iter().filter(|r| r.ltr).collect();
    let effective = effective_values(&ltr, &cache, |_, _| true, &mut reader.budget, &mut reader.conflicts);
    reader.warn(&mut out.warnings);
    let encoded = encoded_glyphs(&font);
    let mut sorted: Vec<(u32, i32)> = effective.into_iter().map(|(k, (v, _))| (k, v)).filter(|&(_, v)| v != 0).collect();
    sorted.sort_unstable_by_key(|&(k, _)| k);
    for (k, v) in sorted {
        let (g1, g2) = split(k);
        if !encoded.contains(&g1) || !encoded.contains(&g2) {
            out.unencoded += 1;
            continue;
        }
        if out.pairs.len() >= limit {
            out.over_limit += 1;
            continue;
        }
        let value = i16::try_from(v).unwrap_or(if v < 0 { i16::MIN } else { i16::MAX });
        if i32::from(value) != v {
            out.clamped += 1;
        }
        out.pairs.insert((g1, g2), value);
    }
    Ok(out)
}

/// Most `cmap` mappings read to find the encoded glyphs.
const MAX_CMAP_MAPPINGS: usize = 4_000_000;

/// The glyphs some `cmap` subtable maps a character to (glyph 0 left out).
fn encoded_glyphs(font: &FontRef) -> HashSet<u16> {
    use skrifa::raw::tables::cmap::{CmapIterLimits, CmapSubtable};
    let mut out = HashSet::new();
    let Ok(cmap) = font.cmap() else { return out };
    let limits = CmapIterLimits::default_for_font(font);
    let mut seen = 0usize;
    for record in cmap.encoding_records() {
        let Ok(subtable) = record.subtable(cmap.offset_data()) else { continue };
        if let CmapSubtable::Format0(t) = &subtable {
            for c in 0u32..256 {
                if let Some(g) = t.map_codepoint(c).and_then(|g| u16::try_from(g.to_u32()).ok()).filter(|&g| g != 0) {
                    out.insert(g);
                }
            }
            continue;
        }
        for (_, g) in subtable.iter_with_limits(limits) {
            seen += 1;
            if seen > MAX_CMAP_MAPPINGS {
                return out;
            }
            if let Ok(g) = u16::try_from(g.to_u32())
                && g != 0
            {
                out.insert(g);
            }
        }
    }
    out
}

/// A `kern` feature record that some script uses: its lookups in the order they apply, and the
/// directions of the scripts that use it.
struct KernRecord {
    lookups: Vec<u16>,
    ltr: bool,
    rtl: bool,
    /// A left-to-right script uses it, not only `DFLT`.
    ltr_script: bool,
}

impl KernRecord {
    fn kerns(&self, direction: Direction) -> bool {
        if direction == Direction::Rtl { self.rtl } else { self.ltr }
    }
}

/// The `kern` feature records, in feature-list order, and whether a language of a script kerns by
/// other lookups than the script's default language system.
fn kern_records(gpos: &Gpos, budget: &mut Budget) -> (Vec<KernRecord>, bool) {
    let nothing = || (Vec::new(), false);
    // The `kern` features' lookups, with one number for each distinct list.
    let mut kern: BTreeMap<u16, (usize, Vec<u16>)> = BTreeMap::new();
    let mut lists: HashMap<Vec<u16>, usize> = HashMap::new();
    if let Ok(features) = gpos.feature_list() {
        for (fi, rec) in features.feature_records().iter().enumerate() {
            let (true, Ok(fi)) = (rec.feature_tag() == Tag::new(b"kern"), u16::try_from(fi)) else { continue };
            let Ok(feature) = rec.feature(features.offset_data()) else { continue };
            let indices = feature.lookup_list_indices();
            if !budget.step(indices.len()) {
                return nothing();
            }
            // Shapers apply a feature's lookups in lookup-list order, whatever order the record lists.
            let mut lookups: Vec<u16> = indices.iter().map(|i| i.get()).collect();
            lookups.sort_unstable();
            lookups.dedup();
            let next = lists.len();
            let number = *lists.entry(lookups.clone()).or_insert(next);
            kern.insert(fi, (number, lookups));
        }
    }
    // Which kinds of script use each feature record.
    let mut used: HashMap<u16, (bool, bool, bool)> = HashMap::new();
    let mut by_language = false;
    if let Ok(scripts) = gpos.script_list() {
        for rec in scripts.script_records() {
            // Records may share one Script and one LangSys, so every record is charged, not only
            // the feature indices it leads to.
            if !budget.step(1) {
                return nothing();
            }
            let tag = rec.script_tag();
            let rtl = is_right_to_left_script(tag.to_be_bytes());
            let dflt = tag == Tag::new(b"DFLT");
            let Ok(script) = rec.script(scripts.offset_data()) else { continue };
            let defaults = script.default_lang_sys().into_iter().flatten();
            let others = script.lang_sys_records().iter().filter_map(|l| l.lang_sys(script.offset_data()).ok());
            // The lists of lookups the script's first kerned language system uses, its default one
            // when that kerns.
            let mut first: Option<BTreeSet<usize>> = None;
            for lang in defaults.chain(others) {
                if !budget.step(1) {
                    return nothing();
                }
                let mut own: BTreeSet<usize> = BTreeSet::new();
                let required = Some(lang.required_feature_index()).filter(|&i| i != 0xFFFF);
                for fi in lang.feature_indices().iter().map(|i| i.get()).chain(required) {
                    if !budget.step(1) {
                        return nothing();
                    }
                    own.extend(kern.get(&fi).map(|(number, _)| *number));
                    let u = used.entry(fi).or_default();
                    if dflt {
                        u.2 = true;
                    } else if rtl {
                        u.1 = true;
                    } else {
                        u.0 = true;
                    }
                }
                // A language system without the feature is an omission, not kerning of its own.
                if own.is_empty() {
                    continue;
                }
                by_language |= first.as_ref().is_some_and(|f| *f != own);
                first.get_or_insert(own);
            }
        }
    }
    let mut out = Vec::new();
    for (fi, (_, lookups)) in kern {
        // A record no script uses is never applied.
        let Some(&(ltr, rtl, dflt)) = used.get(&fi) else { continue };
        out.push(KernRecord { lookups, ltr: ltr || (dflt && !rtl), rtl, ltr_script: ltr });
    }
    (out, by_language)
}

/// Whether some script of the font has a `kern` feature in `GPOS`, with kerning the document can
/// hold or not: shapers then leave the legacy `kern` table alone.
pub(crate) fn has_feature(font: &FontRef) -> bool {
    font.gpos().is_ok_and(|gpos| !kern_records(&gpos, &mut Budget::new()).0.is_empty())
}

/// The lookups of the `kern` feature that right-to-left scripts use and no left-to-right script
/// does; the default script may.
pub(crate) fn right_to_left_lookups(font: &FontRef) -> HashSet<u16> {
    let Ok(gpos) = font.gpos() else { return HashSet::new() };
    let (records, _) = kern_records(&gpos, &mut Budget::new());
    let used = |by: fn(&KernRecord) -> bool| records.iter().filter(move |r| by(r)).flat_map(|r| r.lookups.iter().copied()).collect::<HashSet<u16>>();
    used(|r| r.rtl).difference(&used(|r| r.ltr_script)).copied().collect()
}

/// Whether a pair value moves the glyph by as much as its advance changes, as the kerning of a
/// right-to-left pair does, at every location of a variable font.
pub(crate) fn moves_with_its_advance(v: &ValueRecord) -> bool {
    type Device<'a> = Option<Result<DeviceOrVariationIndex<'a>, ReadError>>;
    // `None` for a device that is no variation index.
    let index = |device: Device| match device {
        None => Some(None),
        Some(Ok(DeviceOrVariationIndex::VariationIndex(i))) => Some(Some((i.delta_set_outer_index(), i.delta_set_inner_index()))),
        Some(_) => None,
    };
    let (placement, advance) = (index(v.x_placement_device()), index(v.x_advance_device()));
    v.x_placement().unwrap_or(0) == v.x_advance().unwrap_or(0) && placement.is_some() && placement == advance
}

/// How the lookups of a font are shared out between the two directions.
#[derive(Default)]
struct Sharing {
    /// Lookups that records of both directions use, whose pairs are told apart by their glyphs.
    both: HashSet<u16>,
    /// Right-to-left kerning that `DFLT` uses as well, for a font without left-to-right kerning.
    rtl_only: HashSet<u16>,
    /// The pairs of the lookups only one direction uses, by [`key`], when some lookup is in `both`.
    own_ltr: HashSet<u32>,
    own_rtl: HashSet<u32>,
    /// By glyph id: whether the glyph is of a script written right to left.
    rtl_glyphs: Vec<bool>,
}

/// The part of a class subtable one direction reads.
struct ClassPart {
    rtl: bool,
    /// By class: whether a member is written right to left.
    rtl_firsts: Vec<bool>,
    rtl_seconds: Vec<bool>,
}

impl ClassPart {
    /// Whether the direction reads the pair of these classes.
    fn has(&self, first: u16, second: u16) -> bool {
        let rtl = |classes: &[bool], class: u16| classes.get(usize::from(class)) == Some(&true);
        (rtl(&self.rtl_firsts, first) || rtl(&self.rtl_seconds, second)) == self.rtl
    }
}

impl Sharing {
    fn new(font: &FontRef, names: &[String], records: &[KernRecord], cache: &HashMap<u16, LookupPairs>, budget: &mut Budget) -> Sharing {
        let used =
            |by: fn(&KernRecord) -> bool| records.iter().filter(move |r| by(r)).flat_map(|r| r.lookups.iter().copied()).collect::<HashSet<u16>>();
        let (ltr, rtl, ltr_script) = (used(|r| r.ltr), used(|r| r.rtl), used(|r| r.ltr_script));
        let (rtl_only, both): (HashSet<u16>, HashSet<u16>) =
            ltr.intersection(&rtl).copied().partition(|li| !ltr_script.contains(li) && cache.get(li).is_some_and(|p| p.moves));
        if both.is_empty() {
            return Sharing { rtl_only, ..Sharing::default() };
        }
        let mut own = |lookups: &HashSet<u16>| -> HashSet<u32> {
            let mut pairs = HashSet::new();
            for li in lookups.iter().filter(|li| !both.contains(*li)) {
                let Some(found) = cache.get(li) else { continue };
                if !budget.step(found.values.len()) {
                    break;
                }
                pairs.extend(found.values.keys().copied());
            }
            pairs
        };
        let own_ltr = own(&ltr.difference(&rtl_only).copied().collect());
        let own_rtl = own(&rtl);
        Sharing { both, rtl_only, own_ltr, own_rtl, rtl_glyphs: right_to_left_glyphs(font, names) }
    }

    fn is_rtl(&self, glyph: u16) -> bool {
        self.rtl_glyphs.get(usize::from(glyph)) == Some(&true)
    }

    /// The lookups of `records` that kern `direction`, each once, in the order they apply.
    fn lookups(&self, direction: Direction, records: &[&KernRecord]) -> Vec<u16> {
        let mut seen = HashSet::new();
        let all = records.iter().flat_map(|r| r.lookups.iter().copied());
        all.filter(|li| direction == Direction::Rtl || !self.rtl_only.contains(li)).filter(|li| seen.insert(*li)).collect()
    }

    /// Whether the value lookup `li` gives the pair `k` counts in `direction`.
    fn keeps(&self, direction: Direction, li: u16, k: u32) -> bool {
        let rtl = direction == Direction::Rtl;
        if !self.both.contains(&li) {
            return rtl || !self.rtl_only.contains(&li);
        }
        let (first, second) = split(k);
        let own = if rtl { &self.own_rtl } else { &self.own_ltr };
        (self.is_rtl(first) || self.is_rtl(second)) == rtl || own.contains(&k)
    }

    /// The part of `sub`, a class subtable of lookup `li`, that `direction` reads; `None` for all
    /// of it.
    fn part(&self, direction: Direction, li: u16, sub: &ClassSub) -> Option<ClassPart> {
        if !self.both.contains(&li) {
            return None;
        }
        let rtl = |classes: &[Vec<u16>]| classes.iter().map(|members| members.iter().any(|&g| self.is_rtl(g))).collect();
        Some(ClassPart { rtl: direction == Direction::Rtl, rtl_firsts: rtl(&sub.firsts), rtl_seconds: rtl(&sub.seconds) })
    }

    /// The first and second classes of `sub` that kern in `direction`, empty ones for the others.
    fn classes<'s>(&self, direction: Direction, li: u16, sub: &'s ClassSub) -> [Vec<&'s [u16]>; 2] {
        let Some(part) = self.part(direction, li, sub) else {
            return [&sub.firsts, &sub.seconds].map(|classes| classes.iter().map(Vec::as_slice).collect());
        };
        let (mut firsts, mut seconds) = (HashSet::new(), HashSet::new());
        for &(c1, c2) in sub.kerned.iter().filter(|(c1, c2)| part.has(*c1, *c2)) {
            firsts.insert(usize::from(c1));
            seconds.insert(usize::from(c2));
        }
        let kept = |classes: &'s [Vec<u16>], kept: HashSet<usize>| -> Vec<&'s [u16]> {
            classes.iter().enumerate().map(|(i, members)| if kept.contains(&i) { members.as_slice() } else { &[] }).collect()
        };
        [kept(&sub.firsts, firsts), kept(&sub.seconds, seconds)]
    }

    /// Every glyph `direction` kerns by itself or by a class. The answer is the same at every
    /// location of a variable font.
    fn glyphs(
        &self,
        direction: Direction,
        lookups: &[u16],
        effective: &Values,
        cache: &HashMap<u16, LookupPairs>,
        budget: &mut Budget,
    ) -> HashSet<u16> {
        let mut out = HashSet::new();
        if !budget.step(effective.len()) {
            return out;
        }
        for &k in effective.keys() {
            let (first, second) = split(k);
            out.extend([first, second]);
        }
        for li in lookups {
            for sub in cache.get(li).map(|pairs| pairs.classes.as_slice()).unwrap_or_default() {
                for members in self.classes(direction, *li, sub).into_iter().flatten() {
                    if !budget.step(members.len()) {
                        return out;
                    }
                    out.extend(members);
                }
            }
        }
        out
    }
}

/// By glyph id, whether a character of the glyph is written right to left, or one of the glyph
/// its name is a form of (`reh-ar.fina`).
fn right_to_left_glyphs(font: &FontRef, names: &[String]) -> Vec<bool> {
    let mut out = vec![false; names.len()];
    for (cp, gid) in font.charmap().mappings() {
        if is_right_to_left(cp)
            && let Some(slot) = usize::try_from(gid.to_u32()).ok().and_then(|g| out.get_mut(g))
        {
            *slot = true;
        }
    }
    let encoded: HashSet<&str> = names.iter().zip(&out).filter(|(_, rtl)| **rtl).map(|(name, _)| name.as_str()).collect();
    for (name, slot) in names.iter().zip(out.iter_mut()) {
        *slot = *slot || name.split_once('.').is_some_and(|(base, _)| encoded.contains(base));
    }
    out
}

/// What one lookup gives.
#[derive(Default)]
struct LookupPairs {
    /// Every pair the lookup applies to with its value, by [`key`].
    values: HashMap<u32, i32>,
    /// Its class subtables, in order.
    classes: Vec<ClassSub>,
    /// A value moves the glyph with its advance: right-to-left kerning.
    moves: bool,
}

/// A class subtable as the lookup applies it.
struct ClassSub {
    /// By first class: the covered glyphs this subtable decides for (earlier subtables of the
    /// lookup took the others), in glyph order.
    firsts: Vec<Vec<u16>>,
    /// By second class: its glyphs, in glyph order. Class 0 is left empty: it is every other glyph.
    seconds: Vec<Vec<u16>>,
    /// The non-zero values of class pairs with a second class other than 0.
    values: Vec<(u16, u16, i32)>,
    /// The class pairs of `values`, and those whose value is 0 here and may not be elsewhere in a
    /// variable font.
    kerned: Vec<(u16, u16)>,
}

fn key(first: u16, second: u16) -> u32 {
    (u32::from(first) << 16) | u32::from(second)
}

fn split(key: u32) -> (u16, u16) {
    ((key >> 16) as u16, (key & 0xFFFF) as u16)
}

/// Whether the value is right-to-left kerning: it moves the glyph, by as much as its advance.
fn moves(v: &ValueRecord) -> bool {
    (v.x_placement().unwrap_or(0) != 0 || v.x_placement_device().is_some()) && moves_with_its_advance(v)
}

/// The first glyph's advance adjustment of a pair value, the variation delta included when the
/// reader has a location.
fn advance(v: &ValueRecord, varied: &mut Option<Varied<'_>>) -> i32 {
    let base = v.x_advance().map_or(0, i32::from);
    let Some(Varied { store, coords, used, deltas }) = varied else { return base };
    let Some(Ok(DeviceOrVariationIndex::VariationIndex(index))) = v.x_advance_device() else { return base };
    let at = DeltaSetIndex { outer: index.delta_set_outer_index(), inner: index.delta_set_inner_index() };
    used.insert((at.outer, at.inner));
    let Some(delta) = deltas.delta(store, at, coords) else { return base };
    // Rounded to whole units, and clamped so a hostile store cannot overflow.
    let sum = (f64::from(base) + delta + 0.5).floor().clamp(-1.0e9, 1.0e9);
    sum as i32
}

/// The location a variable font's values are read at.
struct Varied<'a> {
    store: ItemVariationStore<'a>,
    coords: Vec<F2Dot14>,
    /// The variation indices met, as (outer, inner).
    used: BTreeSet<(u16, u16)>,
    deltas: DeltaWork,
}

struct Budget {
    steps: usize,
    pairs: usize,
    exhausted: bool,
}

impl Budget {
    fn new() -> Self {
        Budget { steps: MAX_STEPS, pairs: MAX_KERN_PAIRS, exhausted: false }
    }

    /// Spends `n` steps; false (and exhausted from then on) when they are not left.
    fn step(&mut self, n: usize) -> bool {
        if self.exhausted || self.steps < n {
            self.exhausted = true;
            return false;
        }
        self.steps -= n;
        true
    }

    fn pair(&mut self) -> bool {
        if self.exhausted || self.pairs == 0 {
            self.exhausted = true;
            return false;
        }
        self.pairs -= 1;
        true
    }
}

struct Reader<'a> {
    glyph_count: usize,
    budget: Budget,
    /// Per glyph: the stamp of the lookup in which a class subtable took it.
    claimed: Vec<u32>,
    lookup_stamp: u32,
    /// Per glyph: the stamp of the subtable whose second class definition lists it.
    listed: Vec<u32>,
    subtable_stamp: u32,
    contextual: usize,
    skipped_classes: usize,
    unreadable: usize,
    /// Pairs two feature records of one direction give different values.
    conflicts: usize,
    /// A language of a script kerns by other lookups than the script's default.
    by_language: bool,
    /// The item variation store and the location the values are read at.
    varied: Option<Varied<'a>>,
}

impl<'a> Reader<'a> {
    fn new(glyph_count: usize) -> Reader<'a> {
        Reader {
            glyph_count,
            budget: Budget::new(),
            claimed: vec![0; glyph_count],
            lookup_stamp: 0,
            listed: vec![0; glyph_count],
            subtable_stamp: 0,
            contextual: 0,
            skipped_classes: 0,
            unreadable: 0,
            conflicts: 0,
            by_language: false,
            varied: None,
        }
    }

    /// Warnings for what was skipped or cut while reading. `fea::PARTIAL_KERNING` and
    /// `fea::CONTEXTUAL_NOT_READ` find them by their words.
    fn warn(&self, warnings: &mut Vec<String>) {
        if self.contextual > 0 {
            warnings.push(format!(
                "{} {lookups}",
                self.contextual,
                lookups = glyphcraft_model::noun(
                    self.contextual,
                    "kerning lookup that is not a pair lookup (contextual kerning) was not read",
                    "kerning lookups that are not pair lookups (contextual kerning) were not read"
                )
            ));
        }
        if self.skipped_classes > 0 {
            warnings.push(format!(
                "{} kerning class {tables} more than {MAX_CLASS_RECORDS} class pairs",
                self.skipped_classes,
                tables = glyphcraft_model::noun(self.skipped_classes, "table was skipped: it has", "tables were skipped: they have")
            ));
        }
        if self.unreadable > 0 {
            warnings.push(format!(
                "{} damaged kerning {lookups} skipped",
                self.unreadable,
                lookups = glyphcraft_model::noun(self.unreadable, "lookup or subtable was", "lookups or subtables were")
            ));
        }
        if self.conflicts > 0 {
            warnings.push(format!(
                "{DIFFERS}: {} {pairs} another value in a second script, and the first was read",
                self.conflicts,
                pairs = glyphcraft_model::noun(self.conflicts, "pair has", "pairs have")
            ));
        }
        if self.by_language {
            warnings.push(format!("{DIFFERS}: a language of a script has kerning of its own"));
        }
        if self.budget.exhausted {
            warnings.push(format!("kerning was read only in part: the font covers more than {MAX_KERN_PAIRS} pairs"));
        }
    }

    fn glyph(&self, g: GlyphId16) -> Option<u16> {
        let g = g.to_u16();
        (usize::from(g) < self.glyph_count).then_some(g)
    }

    fn is_claimed(&self, g: u16) -> bool {
        self.claimed.get(usize::from(g)) == Some(&self.lookup_stamp)
    }

    fn lookup(&mut self, lookup: &skrifa::raw::tables::gpos::PositionLookup) -> LookupPairs {
        let mut out = LookupPairs::default();
        let subtables = match lookup.subtables() {
            Ok(PositionSubtables::Pair(s)) => s,
            Ok(PositionSubtables::EmptyExtension) => return out,
            Ok(_) => {
                self.contextual += 1;
                return out;
            }
            Err(_) => {
                self.unreadable += 1;
                return out;
            }
        };
        self.lookup_stamp = self.lookup_stamp.wrapping_add(1);
        for sub in subtables.iter() {
            if !self.budget.step(1) {
                break;
            }
            match sub {
                Ok(PairPos::Format1(t)) => self.format1(&t, &mut out),
                Ok(PairPos::Format2(t)) => self.format2(&t, &mut out),
                Err(_) => self.unreadable += 1,
            }
            if self.budget.exhausted {
                break;
            }
        }
        out
    }

    fn format1(&mut self, t: &PairPosFormat1, out: &mut LookupPairs) {
        let Ok(coverage) = t.coverage() else {
            self.unreadable += 1;
            return;
        };
        let sets = t.pair_sets();
        for g1 in coverage.iter() {
            if !self.budget.step(1) {
                return;
            }
            let Some(first) = self.glyph(g1).filter(|&g| !self.is_claimed(g)) else { continue };
            let Some(Ok(set)) = coverage.get(g1).map(|i| sets.get(usize::from(i))) else { continue };
            for record in set.pair_value_records().iter() {
                if !self.budget.step(1) {
                    return;
                }
                let Ok(record) = record else { break };
                let Some(second) = self.glyph(record.second_glyph()) else { continue };
                // A pair listed twice: the first record counts.
                if let Entry::Vacant(slot) = out.values.entry(key(first, second)) {
                    if !self.budget.pair() {
                        return;
                    }
                    slot.insert(advance(record.value_record1(), &mut self.varied));
                    out.moves |= moves(record.value_record1());
                }
            }
        }
    }

    fn format2(&mut self, t: &PairPosFormat2, out: &mut LookupPairs) {
        let (Ok(coverage), Ok(class1), Ok(class2)) = (t.coverage(), t.class_def1(), t.class_def2()) else {
            self.unreadable += 1;
            return;
        };
        let (count1, count2) = (usize::from(t.class1_count()), usize::from(t.class2_count()));
        if count1.saturating_mul(count2) > MAX_CLASS_RECORDS {
            self.skipped_classes += 1;
            // A shaper still stops at this subtable for the glyphs it covers.
            for g in coverage.iter() {
                if !self.budget.step(1) {
                    return;
                }
                if let Some(slot) = self.glyph(g).and_then(|g| self.claimed.get_mut(usize::from(g))) {
                    *slot = self.lookup_stamp;
                }
            }
            return;
        }
        if !self.budget.step(count1 + count2) {
            return;
        }
        let mut firsts = vec![Vec::new(); count1];
        for g in coverage.iter() {
            if !self.budget.step(1) {
                return;
            }
            let Some(first) = self.glyph(g).filter(|&g| !self.is_claimed(g)) else { continue };
            // A class past the class count makes a shaper go on to the next subtable.
            let Some(members) = firsts.get_mut(usize::from(class1.get(g))) else { continue };
            members.push(first);
            if let Some(slot) = self.claimed.get_mut(usize::from(first)) {
                *slot = self.lookup_stamp;
            }
        }
        self.subtable_stamp = self.subtable_stamp.wrapping_add(1);
        let mut seconds = vec![Vec::new(); count2];
        for (g, class) in class2.iter() {
            if !self.budget.step(1) {
                return;
            }
            let Some(second) = self.glyph(g) else { continue };
            // Where ranges overlap, the class the table gives the glyph counts, once.
            if class == 0 || class2.get(g) != class || self.listed.get(usize::from(second)) == Some(&self.subtable_stamp) {
                continue;
            }
            // A second class past the class count makes a shaper skip the subtable for that pair:
            // the glyph is in no class, class 0 included.
            if let Some(members) = seconds.get_mut(usize::from(class)) {
                members.push(second);
            }
            if let Some(slot) = self.listed.get_mut(usize::from(second)) {
                *slot = self.subtable_stamp;
            }
        }
        for members in firsts.iter_mut().chain(seconds.iter_mut()) {
            members.sort_unstable();
        }

        let records = t.class_value_records();
        let mut unlisted: Option<Vec<u16>> = None;
        let (mut values, mut kerned) = (Vec::new(), Vec::new());
        for (c1, members1) in firsts.iter().enumerate() {
            if members1.is_empty() {
                continue;
            }
            let Ok(c1) = u16::try_from(c1) else { break };
            for c2 in 0..t.class2_count() {
                if !self.budget.step(1) {
                    return;
                }
                let Some([record, _]) = records.get(c1, c2) else { continue };
                let value = advance(&record, &mut self.varied);
                out.moves |= moves(&record);
                if c2 != 0 && (value != 0 || record.x_advance_device().is_some()) {
                    kerned.push((c1, c2));
                }
                if value == 0 {
                    continue;
                }
                let members2: &[u16] = if c2 == 0 {
                    if unlisted.is_none() {
                        if !self.budget.step(self.glyph_count) {
                            return;
                        }
                        let stamp = self.subtable_stamp;
                        unlisted = Some(
                            (0..self.glyph_count).filter(|&g| self.listed.get(g) != Some(&stamp)).filter_map(|g| u16::try_from(g).ok()).collect(),
                        );
                    }
                    unlisted.as_deref().unwrap_or_default()
                } else {
                    values.push((c1, c2, value));
                    seconds.get(usize::from(c2)).map_or(&[], |m| m.as_slice())
                };
                for &first in members1 {
                    for &second in members2 {
                        if !self.budget.step(1) {
                            return;
                        }
                        if let Entry::Vacant(slot) = out.values.entry(key(first, second)) {
                            if !self.budget.pair() {
                                return;
                            }
                            slot.insert(value);
                        }
                    }
                }
            }
        }
        out.classes.push(ClassSub { firsts, seconds, values, kerned });
    }
}

/// The groups made so far on one side.
#[derive(Default)]
struct SideGroups {
    /// By glyph id.
    of: Vec<Option<u32>>,
    names: Vec<String>,
    sizes: Vec<usize>,
    used: HashSet<String>,
    next_suffix: HashMap<String, u32>,
}

struct Groups<'a> {
    glyph_names: &'a [String],
    left: SideGroups,
    right: SideGroups,
    /// Glyphs that get no group, by glyph id.
    ungrouped: HashSet<u16>,
}

impl<'a> Groups<'a> {
    fn new(glyph_names: &'a [String]) -> Groups<'a> {
        let side = || SideGroups { of: vec![None; glyph_names.len()], ..Default::default() };
        Groups { glyph_names, left: side(), right: side(), ungrouped: HashSet::new() }
    }

    /// No group made from now on has the name of one made before, on either side.
    fn keep_names_apart(&mut self) {
        let used: HashSet<String> = self.left.used.union(&self.right.used).cloned().collect();
        self.left.used.clone_from(&used);
        self.right.used = used;
    }

    fn side(&mut self, side: GroupSide) -> Option<&mut SideGroups> {
        match side {
            GroupSide::Left => Some(&mut self.left),
            GroupSide::Right => Some(&mut self.right),
            GroupSide::Top | GroupSide::Bottom => None,
        }
    }

    fn of(&self, side: GroupSide, glyph: u16) -> Option<u32> {
        let groups = match side {
            GroupSide::Left => &self.left,
            GroupSide::Right => &self.right,
            GroupSide::Top | GroupSide::Bottom => return None,
        };
        groups.of.get(usize::from(glyph)).copied().flatten()
    }

    fn name(&self, side: GroupSide, group: u32) -> Option<&str> {
        let groups = match side {
            GroupSide::Left => &self.left,
            GroupSide::Right => &self.right,
            GroupSide::Top | GroupSide::Bottom => return None,
        };
        groups.names.get(group as usize).map(String::as_str)
    }

    /// The group that stands for a class with these members (in glyph order) on `side`: a new
    /// group of the members that have none on that side yet, else the group that has exactly
    /// these members, else none (the class's pairs are then stored glyph by glyph). Glyphs that
    /// get no group are left out.
    fn represent(&mut self, side: GroupSide, members: &[u16]) -> Option<u32> {
        let names = self.glyph_names;
        let members: Vec<u16> = members.iter().copied().filter(|g| !self.ungrouped.contains(g)).collect();
        let groups = self.side(side)?;
        let unassigned: Vec<u16> = members.iter().copied().filter(|&g| groups.of.get(usize::from(g)) == Some(&None)).collect();
        if let Some(&first) = unassigned.first() {
            let base = group_name(names.get(usize::from(first)).map_or("group", String::as_str));
            let name = unique(groups, base);
            let id = u32::try_from(groups.names.len()).ok()?;
            groups.used.insert(name.clone());
            groups.names.push(name);
            groups.sizes.push(unassigned.len());
            for g in unassigned {
                if let Some(slot) = groups.of.get_mut(usize::from(g)) {
                    *slot = Some(id);
                }
            }
            return Some(id);
        }
        let id = groups.of.get(usize::from(*members.first()?)).copied().flatten()?;
        let same = members.iter().all(|&g| groups.of.get(usize::from(g)) == Some(&Some(id)));
        (same && groups.sizes.get(id as usize) == Some(&members.len())).then_some(id)
    }

    fn into_kern_groups(self) -> Vec<KernGroups> {
        let name = |side: &SideGroups, g: usize| side.of.get(g).copied().flatten().and_then(|id| side.names.get(id as usize).cloned());
        (0..self.glyph_names.len()).map(|g| KernGroups { left: name(&self.left, g), right: name(&self.right, g), top: None, bottom: None }).collect()
    }
}

/// A group name from a glyph name: characters a group name may not hold become `_`.
fn group_name(glyph: &str) -> String {
    let mut out = String::new();
    for c in glyph.chars() {
        if out.len() >= MAX_GROUP_NAME_LEN {
            break;
        }
        out.push(if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-') { c } else { '_' });
    }
    if check_group_name(&out).is_err() { "group".into() } else { out }
}

/// `base`, or `base.1`, `base.2`… when a group on this side already has that name.
fn unique(groups: &mut SideGroups, base: String) -> String {
    if !groups.used.contains(&base) {
        return base;
    }
    // Room for the suffix within the name limit.
    let mut stem = base.clone();
    while stem.len() > MAX_GROUP_NAME_LEN - 11 {
        stem.pop();
    }
    let next = groups.next_suffix.entry(base).or_insert(1);
    loop {
        let candidate = format!("{stem}.{next}");
        *next = next.wrapping_add(1);
        if !groups.used.contains(&candidate) {
            return candidate;
        }
    }
}

/// The value of every covered pair, by [`key`], with the index of the record it is from.
type Values = HashMap<u32, (i32, usize)>;

/// The value of every covered pair: the first record that covers it, its lookups added up.
/// `keeps` says whether the value a lookup gives a pair counts. `conflicts` counts the pairs a
/// later record gives another value.
fn effective_values(
    records: &[&KernRecord],
    cache: &HashMap<u16, LookupPairs>,
    keeps: impl Fn(u16, u32) -> bool,
    budget: &mut Budget,
    conflicts: &mut usize,
) -> Values {
    let mut effective: Values = HashMap::new();
    let mut differing: HashSet<u32> = HashSet::new();
    for (ri, rec) in records.iter().enumerate() {
        // The record's own values of pairs an earlier record has.
        let mut again: HashMap<u32, i32> = HashMap::new();
        for li in &rec.lookups {
            let Some(pairs) = cache.get(li) else { continue };
            if !budget.step(pairs.values.len()) {
                break;
            }
            for (&k, &v) in pairs.values.iter().filter(|(k, _)| keeps(*li, **k)) {
                match effective.entry(k) {
                    Entry::Occupied(mut slot) if slot.get().1 == ri => slot.get_mut().0 = slot.get().0.saturating_add(v),
                    Entry::Occupied(_) => {
                        let own = again.entry(k).or_insert(0);
                        *own = own.saturating_add(v);
                    }
                    Entry::Vacant(slot) => {
                        slot.insert((v, ri));
                    }
                }
            }
        }
        differing.extend(again.into_iter().filter(|(k, v)| effective.get(k).is_some_and(|(first, _)| first != v)).map(|(k, _)| k));
    }
    *conflicts = conflicts.saturating_add(differing.len());
    effective
}

/// One direction's kerning, from its `lookups` and the value of every pair they cover: group pairs
/// for the class pairs, then a glyph pair for every covered pair whose value the group pairs do not
/// give.
fn direction_table(
    direction: Direction,
    lookups: &[u16],
    effective: Values,
    cache: &HashMap<u16, LookupPairs>,
    sharing: &Sharing,
    groups: &mut Groups,
    names: &[String],
) -> Vec<KernFirst> {
    let (side1, side2) = (facing(direction, Position::First), facing(direction, Position::Second));

    // Group pairs, the first for each pair of groups.
    let mut group_pairs: HashMap<(u32, u32), i32> = HashMap::new();
    let mut order: Vec<(u32, u32, i32)> = Vec::new();
    for li in lookups {
        let Some(pairs) = cache.get(li) else { continue };
        for sub in &pairs.classes {
            let part = sharing.part(direction, *li, sub);
            let [firsts, seconds] = sharing.classes(direction, *li, sub);
            let reps1: Vec<Option<u32>> = firsts.iter().map(|m| groups.represent(side1, m)).collect();
            let reps2: Vec<Option<u32>> = seconds.iter().map(|m| groups.represent(side2, m)).collect();
            for &(c1, c2, value) in sub.values.iter().filter(|(c1, c2, _)| part.as_ref().is_none_or(|p| p.has(*c1, *c2))) {
                let (Some(Some(a)), Some(Some(b))) = (reps1.get(usize::from(c1)), reps2.get(usize::from(c2))) else { continue };
                if let Entry::Vacant(slot) = group_pairs.entry((*a, *b)) {
                    slot.insert(value);
                    order.push((*a, *b, value));
                }
            }
        }
    }

    // Glyph pairs where the group pairs give another value.
    let mut exceptions: Vec<(u32, i32)> = effective
        .into_iter()
        .filter(|&(k, (v, _))| {
            let (g1, g2) = split(k);
            let grouped = groups.of(side1, g1).zip(groups.of(side2, g2)).and_then(|p| group_pairs.get(&p)).copied().unwrap_or(0);
            grouped != v
        })
        .map(|(k, (v, _))| (k, v))
        .collect();
    exceptions.sort_unstable_by_key(|&(k, _)| k);

    let mut firsts: Vec<KernFirst> = Vec::new();
    let mut at: HashMap<u32, usize> = HashMap::new();
    for (a, b, value) in order {
        let (Some(n1), Some(n2)) = (groups.name(side1, a), groups.name(side2, b)) else { continue };
        let second = Side::Group(n2.to_string()).stored(direction, Position::Second);
        let i = *at.entry(a).or_insert_with(|| {
            firsts.push(KernFirst { first: Side::Group(n1.to_string()).stored(direction, Position::First), seconds: Vec::new() });
            firsts.len() - 1
        });
        if let Some(f) = firsts.get_mut(i) {
            f.seconds.push((second, f64::from(value)));
        }
    }
    let mut current: Option<u16> = None;
    for (k, value) in exceptions {
        let (g1, g2) = split(k);
        let (Some(n1), Some(n2)) = (names.get(usize::from(g1)), names.get(usize::from(g2))) else { continue };
        if current != Some(g1) {
            firsts.push(KernFirst { first: n1.clone(), seconds: Vec::new() });
            current = Some(g1);
        }
        if let Some(f) = firsts.last_mut() {
            f.seconds.push((n2.clone(), f64::from(value)));
        }
    }
    firsts
}
