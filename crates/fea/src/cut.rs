//! Takes the glyphs a font is made without out of its finished `GSUB`, `GPOS` and `GDEF`.
//!
//! The feature code is compiled with every glyph of the source, the left-out ones numbered behind
//! the kept ones, and [`cut`] then removes those. So the compiler reads the code as written (its
//! errors, lookup boundaries, flags and classes), and no kept glyph changes its number.
//!
//! What holds after the cut: **every rule that stays acts on the glyphs that stay exactly as in
//! the full font.**
//! - A rule with a place that no kept glyph can fill goes: it could never apply. A class that
//!   keeps some of its glyphs is narrowed. So nothing applies more widely, and a rule that stops
//!   others (`ignore`) goes only when it could not apply.
//! - A contextual rule stays when the lookups it calls have become empty: it still stops the rules
//!   behind it. A reverse chaining rule without its result does the same, by leaving the glyph as
//!   it is.
//! - An alternate that goes lets those behind it move up.
//! - A class pair subtable stays while a first glyph is left, whatever is left of its second
//!   classes: a pair that starts with that glyph ends there and never reaches the subtables
//!   behind it.
//! - Lookups, mark glyph sets, the script and language records and the records of feature
//!   variations stay, empty if need be: other tables number them, and a language without its record
//!   would get the features of the default one. A mark or base keeps its place without anchors.
//! - A feature tag goes when the cut leaves all of its lookups without effect, in every language
//!   and variation. Only the numbers of features change.
//!
//! [`check`] then walks every glyph id of the three tables and refuses one the font does not have.
//! Its patterns name all fields of each table, so that a new field does not compile unread.
//!
//! The structure follows the `subset_glyphs` methods of fontTools' subsetter
//! (`Lib/fontTools/subset/__init__.py`, fontTools 4.66.1, MIT License, Copyright 2013 Google, Inc.),
//! which drops class pair subtables without a second class, reverse chaining rules without a
//! result and empty language records; see above for why they stay here.

use std::collections::{BTreeMap, BTreeSet};

use write_fonts_052::tables::gdef::{AttachList, Gdef, LigCaretList, MarkGlyphSets};
use write_fonts_052::tables::gpos::{
    CursivePosFormat1, ExtensionPosFormat1, ExtensionSubtable as PosExtension, Gpos, MarkArray, MarkBasePosFormat1, MarkLigPosFormat1,
    MarkMarkPosFormat1, PairPos, PairPosFormat1, PairPosFormat2, PairSet, PairValueRecord, PositionChainContext, PositionLookup,
    PositionSequenceContext, SinglePos, SinglePosFormat1, SinglePosFormat2,
};
use write_fonts_052::tables::gsub::{
    AlternateSet, AlternateSubstFormat1, ExtensionSubstFormat1, ExtensionSubtable as SubstExtension, Gsub, Ligature, LigatureSet,
    LigatureSubstFormat1, MultipleSubstFormat1, ReverseChainSingleSubstFormat1, Sequence, SingleSubst, SingleSubstFormat1, SingleSubstFormat2,
    SubstitutionChainContext, SubstitutionLookup, SubstitutionSequenceContext,
};
use write_fonts_052::tables::layout::{
    ChainedSequenceContext, ChainedSequenceContextFormat1, ChainedSequenceContextFormat2, ChainedSequenceContextFormat3, ChainedSequenceRule,
    ClassDef, CoverageTable, FeatureList, FeatureVariations, LangSys, Lookup, ScriptList, SequenceContext, SequenceContextFormat1,
    SequenceContextFormat2, SequenceContextFormat3, SequenceLookupRecord, SequenceRule,
};

use crate::{GlyphId16, Tag};

/// Marks a language system without a required feature.
const NO_FEATURE: u16 = 0xFFFF;

/// Takes every glyph with an id of `kept` or more out of the tables, then checks them.
///
/// The ids below `kept` are the glyphs of the font; they stay as they are. The last step before
/// the tables are written: what is added later must not name a left-out glyph.
pub(crate) fn cut(kept: usize, gsub: &mut Option<Gsub>, gpos: &mut Option<Gpos>, gdef: &mut Option<Gdef>) -> Result<(), String> {
    let glyphs = Kept(kept);
    if let Some(gsub) = gsub.as_mut() {
        let effects = |gsub: &Gsub| gsub.lookup_list.lookups.iter().map(|l| subst_effect(l)).collect::<Vec<_>>();
        let before = acting(&effects(gsub));
        for lookup in &mut gsub.lookup_list.lookups {
            cut_subst(lookup, glyphs);
        }
        let after = acting(&effects(gsub));
        drop_features(&mut gsub.script_list, &mut gsub.feature_list, gsub.feature_variations.as_mut(), &before, &after);
    }
    if let Some(gpos) = gpos.as_mut() {
        let effects = |gpos: &Gpos| gpos.lookup_list.lookups.iter().map(|l| pos_effect(l)).collect::<Vec<_>>();
        let before = acting(&effects(gpos));
        for lookup in &mut gpos.lookup_list.lookups {
            cut_pos(lookup, glyphs);
        }
        let after = acting(&effects(gpos));
        drop_features(&mut gpos.script_list, &mut gpos.feature_list, gpos.feature_variations.as_mut(), &before, &after);
    }
    if let Some(gdef) = gdef.as_mut() {
        cut_gdef(gdef, glyphs);
    }
    check(kept, gsub.as_ref(), gpos.as_ref(), gdef.as_ref())
}

/// Refuses tables that name a glyph with an id of `kept` or more.
pub(crate) fn check(kept: usize, gsub: Option<&Gsub>, gpos: Option<&Gpos>, gdef: Option<&Gdef>) -> Result<(), String> {
    let refuse = |table: &str, walk: &dyn Fn(See)| {
        let mut found: Option<GlyphId16> = None;
        walk(&mut |glyph| {
            if found.is_none() && !Kept(kept).has(glyph) {
                found = Some(glyph);
            }
        });
        found.map_or(Ok(()), |glyph| Err(format!("the {table} table names glyph {} of a font with {kept} glyphs", glyph.to_u16())))
    };
    if let Some(gsub) = gsub {
        refuse("GSUB", &|see| gsub.lookup_list.lookups.iter().for_each(|lookup| see_subst(lookup, see)))?;
    }
    if let Some(gpos) = gpos {
        refuse("GPOS", &|see| gpos.lookup_list.lookups.iter().for_each(|lookup| see_pos(lookup, see)))?;
    }
    if let Some(gdef) = gdef {
        refuse("GDEF", &|see| see_gdef(gdef, see))?;
    }
    Ok(())
}

type See<'a> = &'a mut dyn FnMut(GlyphId16);

/// How many glyphs the font has: the ids below it are kept, all others are left out.
#[derive(Clone, Copy)]
struct Kept(usize);

impl Kept {
    fn has(self, glyph: GlyphId16) -> bool {
        usize::from(glyph.to_u16()) < self.0
    }

    fn has_all(self, glyphs: &[GlyphId16]) -> bool {
        glyphs.iter().all(|&glyph| self.has(glyph))
    }

    /// Whether glyphs are left in `coverage`, which keeps those that `stays` takes.
    fn covered_if(self, coverage: &mut CoverageTable, stays: impl Fn(GlyphId16) -> bool) -> bool {
        let glyphs: Vec<GlyphId16> = coverage.iter().filter(|&glyph| self.has(glyph) && stays(glyph)).collect();
        let any = !glyphs.is_empty();
        *coverage = glyphs.into();
        any
    }

    fn covered(self, coverage: &mut CoverageTable) -> bool {
        self.covered_if(coverage, |_| true)
    }

    /// Whether every one of the places a rule in coverage form has can still be filled.
    fn places<'a, C: std::ops::DerefMut<Target = CoverageTable> + 'a>(self, places: impl IntoIterator<Item = &'a mut C>) -> bool {
        places.into_iter().all(|coverage| self.covered(coverage))
    }

    /// Whether rows are left of `rows`, one for each glyph of `coverage` in its order. `row` cuts
    /// a row and says whether it stays.
    fn rows<T>(self, coverage: &mut CoverageTable, rows: &mut Vec<T>, mut row: impl FnMut(GlyphId16, &mut T) -> bool) -> bool {
        let mut glyphs = Vec::new();
        let mut left = Vec::new();
        for (glyph, mut entry) in coverage.iter().zip(std::mem::take(rows)) {
            if self.has(glyph) && row(glyph, &mut entry) {
                glyphs.push(glyph);
                left.push(entry);
            }
        }
        *coverage = glyphs.into();
        *rows = left;
        !rows.is_empty()
    }

    /// Cuts `classes` and gives those a kept glyph is in, also class 0, which holds the glyphs
    /// the table does not name.
    fn classes(self, classes: &mut ClassDef) -> BTreeSet<u16> {
        let named: BTreeMap<GlyphId16, u16> = classes.iter().filter(|&(glyph, class)| class != 0 && self.has(glyph)).collect();
        let mut left: BTreeSet<u16> = named.values().copied().collect();
        if named.len() < self.0 {
            left.insert(0);
        }
        *classes = named.into_iter().collect();
        left
    }

    /// Cuts `classes` and numbers those left without gaps, as the rows of a class pair subtable
    /// need them. Gives the old number of each; class 0 always has a row.
    fn renumbered(self, classes: &mut ClassDef) -> Vec<u16> {
        let mut left = self.classes(classes);
        left.insert(0);
        let old: Vec<u16> = left.into_iter().collect();
        *classes = classes.iter().filter_map(|(glyph, class)| Some((glyph, number(&old, class)?))).collect();
        old
    }

    /// Cuts the marks and numbers the mark classes left without gaps. Gives the old number of
    /// each; none is left when no mark is.
    fn marks(self, coverage: &mut CoverageTable, marks: &mut MarkArray) -> Vec<u16> {
        self.rows(coverage, &mut marks.mark_records, |_, _| true);
        let old: Vec<u16> = marks.mark_records.iter().map(|mark| mark.mark_class).collect::<BTreeSet<_>>().into_iter().collect();
        for mark in &mut marks.mark_records {
            mark.mark_class = number(&old, mark.mark_class).unwrap_or_default();
        }
        old
    }
}

/// The new number of the class that had the number `class`; `old` is sorted.
fn number(old: &[u16], class: u16) -> Option<u16> {
    old.binary_search(&class).ok().and_then(|new| u16::try_from(new).ok())
}

/// Keeps the entries at the places in `stay`, which is sorted.
fn pick<T>(entries: &mut Vec<T>, stay: &[u16]) {
    let mut place = 0usize;
    entries.retain(|_| {
        let stays = u16::try_from(place).is_ok_and(|place| stay.binary_search(&place).is_ok());
        place = place.saturating_add(1);
        stays
    });
}

/// The glyph that a substitution by distance gives.
fn shifted(glyph: GlyphId16, by: i16) -> GlyphId16 {
    GlyphId16::new(glyph.to_u16().wrapping_add_signed(by))
}

trait Subtable {
    /// Takes the left-out glyphs out; whether the subtable still does something.
    fn cut(&mut self, kept: Kept) -> bool;

    /// Shows every glyph id of the subtable.
    fn see(&self, see: See);

    /// The lookups a contextual subtable calls, which are all it does; `None` for the others.
    fn calls(&self) -> Option<Vec<u16>> {
        None
    }

    /// Whether all it does is to stop the subtables behind it.
    fn only_stops(&self) -> bool {
        false
    }
}

fn cut_lookup<T: Subtable>(lookup: &mut Lookup<T>, kept: Kept) {
    lookup.subtables.retain_mut(|subtable| subtable.cut(kept));
    while lookup.subtables.last().is_some_and(|subtable| subtable.only_stops()) {
        lookup.subtables.pop();
    }
}

fn see_lookup<T: Subtable>(lookup: &Lookup<T>, see: See) {
    for subtable in &lookup.subtables {
        subtable.see(see);
    }
}

/// What a lookup does by itself.
#[derive(Debug, PartialEq)]
enum Effect {
    Acts,
    /// Nothing but call these lookups.
    Calls(BTreeSet<u16>),
}

fn effect<T: Subtable>(lookup: &Lookup<T>) -> Effect {
    let mut called = BTreeSet::new();
    for subtable in &lookup.subtables {
        match subtable.calls() {
            Some(calls) => called.extend(calls),
            None => return Effect::Acts,
        }
    }
    Effect::Calls(called)
}

/// Which lookups can change text, by themselves or through one they call.
fn acting(effects: &[Effect]) -> Vec<bool> {
    let mut callers: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    let mut open = Vec::new();
    for (index, effect) in effects.iter().enumerate() {
        match effect {
            Effect::Acts => open.push(index),
            Effect::Calls(called) => called.iter().for_each(|&called| callers.entry(called.into()).or_default().push(index)),
        }
    }
    let mut acts = vec![false; effects.len()];
    while let Some(index) = open.pop() {
        if let Some(known) = acts.get_mut(index)
            && !std::mem::replace(known, true)
        {
            open.extend(callers.remove(&index).unwrap_or_default());
        }
    }
    acts
}

/// Drops the features that acted `before` the cut and do not `after` it. By tag, over all
/// languages and variations: a shaper can look for a feature that one language lacks in another.
/// A feature that never acted (`size`) stays.
fn drop_features(
    scripts: &mut ScriptList,
    features: &mut FeatureList,
    mut variations: Option<&mut FeatureVariations>,
    before: &[bool],
    after: &[bool],
) {
    let any = |lookups: &[u16], acts: &[bool]| lookups.iter().any(|&lookup| acts.get(usize::from(lookup)).copied().unwrap_or_default());
    let mut acted: BTreeSet<Tag> = BTreeSet::new();
    let mut acting: BTreeSet<Tag> = BTreeSet::new();
    let mut note = |tag: Tag, lookups: &[u16]| {
        if any(lookups, before) {
            acted.insert(tag);
        }
        if any(lookups, after) {
            acting.insert(tag);
        }
    };
    for record in &features.feature_records {
        note(record.feature_tag, &record.feature.lookup_list_indices);
    }
    for record in variations.iter().flat_map(|variations| &variations.feature_variation_records) {
        for other in record.feature_table_substitution.as_ref().into_iter().flat_map(|table| &table.substitutions) {
            if let Some(feature) = features.feature_records.get(usize::from(other.feature_index)) {
                note(feature.feature_tag, &other.alternate_feature.lookup_list_indices);
            }
        }
    }
    let mut numbers: Vec<Option<u16>> = Vec::with_capacity(features.feature_records.len());
    let mut left = Vec::new();
    for record in std::mem::take(&mut features.feature_records) {
        if acted.contains(&record.feature_tag) && !acting.contains(&record.feature_tag) {
            numbers.push(None);
        } else {
            numbers.push(u16::try_from(left.len()).ok());
            left.push(record);
        }
    }
    features.feature_records = left;
    let new = |old: u16| numbers.get(usize::from(old)).copied().flatten();
    let renumber = |system: &mut LangSys| {
        system.required_feature_index = new(system.required_feature_index).unwrap_or(NO_FEATURE);
        system.feature_indices = system.feature_indices.iter().filter_map(|&old| new(old)).collect();
    };
    for record in &mut scripts.script_records {
        let script = &mut *record.script;
        script.default_lang_sys.as_mut().into_iter().for_each(renumber);
        script.lang_sys_records.iter_mut().for_each(|record| renumber(&mut record.lang_sys));
    }
    // A record without features left stays: where its conditions hold, the records behind it don't count.
    for record in variations.iter_mut().flat_map(|variations| &mut variations.feature_variation_records) {
        if let Some(table) = record.feature_table_substitution.as_mut() {
            table.substitutions.retain_mut(|other| match new(other.feature_index) {
                Some(index) => {
                    other.feature_index = index;
                    true
                }
                None => false,
            });
        }
    }
}

/// `$body` for whichever lookup `$lookup` holds.
macro_rules! any_subst {
    ($lookup:expr, $inner:ident => $body:expr) => {
        match $lookup {
            SubstitutionLookup::Single($inner) => $body,
            SubstitutionLookup::Multiple($inner) => $body,
            SubstitutionLookup::Alternate($inner) => $body,
            SubstitutionLookup::Ligature($inner) => $body,
            SubstitutionLookup::Contextual($inner) => $body,
            SubstitutionLookup::ChainContextual($inner) => $body,
            SubstitutionLookup::Extension($inner) => $body,
            SubstitutionLookup::Reverse($inner) => $body,
        }
    };
}

macro_rules! any_pos {
    ($lookup:expr, $inner:ident => $body:expr) => {
        match $lookup {
            PositionLookup::Single($inner) => $body,
            PositionLookup::Pair($inner) => $body,
            PositionLookup::Cursive($inner) => $body,
            PositionLookup::MarkToBase($inner) => $body,
            PositionLookup::MarkToLig($inner) => $body,
            PositionLookup::MarkToMark($inner) => $body,
            PositionLookup::Contextual($inner) => $body,
            PositionLookup::ChainContextual($inner) => $body,
            PositionLookup::Extension($inner) => $body,
        }
    };
}

/// An extension lookup has its real type in its subtables, so an empty one becomes an empty
/// lookup of a plain type.
fn cut_subst(lookup: &mut SubstitutionLookup, kept: Kept) {
    any_subst!(&mut *lookup, inner => cut_lookup(inner, kept));
    if let SubstitutionLookup::Extension(empty) = lookup
        && empty.subtables.is_empty()
    {
        *lookup = SubstitutionLookup::Single(Lookup {
            lookup_flag: empty.lookup_flag,
            subtables: Vec::new(),
            mark_filtering_set: empty.mark_filtering_set,
        });
    }
}

fn cut_pos(lookup: &mut PositionLookup, kept: Kept) {
    any_pos!(&mut *lookup, inner => cut_lookup(inner, kept));
    if let PositionLookup::Extension(empty) = lookup
        && empty.subtables.is_empty()
    {
        *lookup =
            PositionLookup::Single(Lookup { lookup_flag: empty.lookup_flag, subtables: Vec::new(), mark_filtering_set: empty.mark_filtering_set });
    }
}

fn see_subst(lookup: &SubstitutionLookup, see: See) {
    any_subst!(lookup, inner => see_lookup(inner, see));
}

fn see_pos(lookup: &PositionLookup, see: See) {
    any_pos!(lookup, inner => see_lookup(inner, see));
}

fn subst_effect(lookup: &SubstitutionLookup) -> Effect {
    any_subst!(lookup, inner => effect(inner))
}

fn pos_effect(lookup: &PositionLookup) -> Effect {
    any_pos!(lookup, inner => effect(inner))
}

/// The subtables that hold another one.
macro_rules! subtables_within {
    ($($outer:ty: |$this:ident| $inner:expr;)*) => {
        $(impl Subtable for $outer {
            fn cut(&mut self, kept: Kept) -> bool {
                let $this = self;
                $inner.cut(kept)
            }

            fn see(&self, see: See) {
                let $this = self;
                $inner.see(see);
            }

            fn calls(&self) -> Option<Vec<u16>> {
                let $this = self;
                $inner.calls()
            }

            fn only_stops(&self) -> bool {
                let $this = self;
                $inner.only_stops()
            }
        })*
    };
}

subtables_within! {
    SubstitutionSequenceContext: |this| **this;
    SubstitutionChainContext: |this| **this;
    PositionSequenceContext: |this| **this;
    PositionChainContext: |this| **this;
}

macro_rules! extensions {
    ($name:ident, $of:ident: $($variant:ident)*) => {
        impl<T: Subtable> Subtable for $of<T> {
            fn cut(&mut self, kept: Kept) -> bool {
                self.extension.cut(kept)
            }

            fn see(&self, see: See) {
                self.extension.see(see);
            }

            fn calls(&self) -> Option<Vec<u16>> {
                self.extension.calls()
            }

            fn only_stops(&self) -> bool {
                self.extension.only_stops()
            }
        }

        impl Subtable for $name {
            fn cut(&mut self, kept: Kept) -> bool {
                match self {
                    $(Self::$variant(inner) => inner.cut(kept),)*
                }
            }

            fn see(&self, see: See) {
                match self {
                    $(Self::$variant(inner) => inner.see(see),)*
                }
            }

            fn calls(&self) -> Option<Vec<u16>> {
                match self {
                    $(Self::$variant(inner) => inner.calls(),)*
                }
            }

            fn only_stops(&self) -> bool {
                match self {
                    $(Self::$variant(inner) => inner.only_stops(),)*
                }
            }
        }
    };
}

extensions!(SubstExtension, ExtensionSubstFormat1: Single Multiple Alternate Ligature Contextual ChainContextual Reverse);
extensions!(PosExtension, ExtensionPosFormat1: Single Pair Cursive MarkToBase MarkToLig MarkToMark Contextual ChainContextual);

fn see_all(glyphs: impl IntoIterator<Item = GlyphId16>, see: See) {
    glyphs.into_iter().for_each(see);
}

impl Subtable for SingleSubst {
    fn cut(&mut self, kept: Kept) -> bool {
        match self {
            Self::Format1(SingleSubstFormat1 { coverage, delta_glyph_id }) => {
                let by = *delta_glyph_id;
                kept.covered_if(coverage, |glyph| kept.has(shifted(glyph, by)))
            }
            Self::Format2(SingleSubstFormat2 { coverage, substitute_glyph_ids }) => kept.rows(coverage, substitute_glyph_ids, |_, to| kept.has(*to)),
        }
    }

    fn see(&self, see: See) {
        match self {
            Self::Format1(SingleSubstFormat1 { coverage, delta_glyph_id }) => {
                see_all(coverage.iter().flat_map(|glyph| [glyph, shifted(glyph, *delta_glyph_id)]), see);
            }
            Self::Format2(SingleSubstFormat2 { coverage, substitute_glyph_ids }) => {
                see_all(coverage.iter().chain(substitute_glyph_ids.iter().copied()), see);
            }
        }
    }
}

impl Subtable for MultipleSubstFormat1 {
    fn cut(&mut self, kept: Kept) -> bool {
        kept.rows(&mut self.coverage, &mut self.sequences, |_, sequence| kept.has_all(&sequence.substitute_glyph_ids))
    }

    fn see(&self, see: See) {
        let Self { coverage, sequences } = self;
        see_all(coverage.iter(), see);
        for sequence in sequences {
            let Sequence { substitute_glyph_ids } = &**sequence;
            see_all(substitute_glyph_ids.iter().copied(), see);
        }
    }
}

impl Subtable for AlternateSubstFormat1 {
    fn cut(&mut self, kept: Kept) -> bool {
        kept.rows(&mut self.coverage, &mut self.alternate_sets, |_, set| {
            set.alternate_glyph_ids.retain(|&glyph| kept.has(glyph));
            !set.alternate_glyph_ids.is_empty()
        })
    }

    fn see(&self, see: See) {
        let Self { coverage, alternate_sets } = self;
        see_all(coverage.iter(), see);
        for set in alternate_sets {
            let AlternateSet { alternate_glyph_ids } = &**set;
            see_all(alternate_glyph_ids.iter().copied(), see);
        }
    }
}

impl Subtable for LigatureSubstFormat1 {
    fn cut(&mut self, kept: Kept) -> bool {
        kept.rows(&mut self.coverage, &mut self.ligature_sets, |_, set| {
            set.ligatures.retain(|ligature| kept.has(ligature.ligature_glyph) && kept.has_all(&ligature.component_glyph_ids));
            !set.ligatures.is_empty()
        })
    }

    fn see(&self, see: See) {
        let Self { coverage, ligature_sets } = self;
        see_all(coverage.iter(), see);
        for set in ligature_sets {
            let LigatureSet { ligatures } = &**set;
            for ligature in ligatures {
                let Ligature { ligature_glyph, component_glyph_ids } = &**ligature;
                see(*ligature_glyph);
                see_all(component_glyph_ids.iter().copied(), see);
            }
        }
    }
}

impl Subtable for ReverseChainSingleSubstFormat1 {
    fn cut(&mut self, kept: Kept) -> bool {
        kept.places(self.backtrack_coverages.iter_mut().chain(&mut self.lookahead_coverages))
            && kept.rows(&mut self.coverage, &mut self.substitute_glyph_ids, |glyph, to| {
                if !kept.has(*to) {
                    *to = glyph;
                }
                true
            })
    }

    fn see(&self, see: See) {
        let Self { coverage, backtrack_coverages, lookahead_coverages, substitute_glyph_ids } = self;
        see_all(coverage.iter().chain(substitute_glyph_ids.iter().copied()), see);
        for place in backtrack_coverages.iter().chain(lookahead_coverages) {
            see_all(place.iter(), see);
        }
    }

    fn only_stops(&self) -> bool {
        self.coverage.iter().eq(self.substitute_glyph_ids.iter().copied())
    }
}

impl Subtable for SinglePos {
    fn cut(&mut self, kept: Kept) -> bool {
        match self {
            Self::Format1(table) => kept.covered(&mut table.coverage),
            Self::Format2(table) => kept.rows(&mut table.coverage, &mut table.value_records, |_, _| true),
        }
    }

    fn see(&self, see: See) {
        match self {
            Self::Format1(SinglePosFormat1 { coverage, value_record: _ }) => see_all(coverage.iter(), see),
            Self::Format2(SinglePosFormat2 { coverage, value_records: _ }) => see_all(coverage.iter(), see),
        }
    }
}

impl Subtable for PairPos {
    fn cut(&mut self, kept: Kept) -> bool {
        match self {
            // A first glyph without the second one goes on to the next subtable, so it can go.
            Self::Format1(table) => kept.rows(&mut table.coverage, &mut table.pair_sets, |_, set| {
                set.pair_value_records.retain(|pair| kept.has(pair.second_glyph));
                !set.pair_value_records.is_empty()
            }),
            Self::Format2(table) => {
                if !kept.covered(&mut table.coverage) {
                    return false;
                }
                let first = kept.renumbered(&mut table.class_def1);
                let second = kept.renumbered(&mut table.class_def2);
                pick(&mut table.class1_records, &first);
                for record in &mut table.class1_records {
                    pick(&mut record.class2_records, &second);
                }
                true
            }
        }
    }

    fn see(&self, see: See) {
        match self {
            Self::Format1(PairPosFormat1 { coverage, pair_sets }) => {
                see_all(coverage.iter(), see);
                for set in pair_sets {
                    let PairSet { pair_value_records } = &**set;
                    for PairValueRecord { second_glyph, value_record1: _, value_record2: _ } in pair_value_records {
                        see(*second_glyph);
                    }
                }
            }
            Self::Format2(PairPosFormat2 { coverage, class_def1, class_def2, class1_records: _ }) => {
                see_all(coverage.iter(), see);
                see_all(class_def1.iter().chain(class_def2.iter()).map(|(glyph, _)| glyph), see);
            }
        }
    }
}

impl Subtable for CursivePosFormat1 {
    fn cut(&mut self, kept: Kept) -> bool {
        kept.rows(&mut self.coverage, &mut self.entry_exit_record, |_, _| true)
    }

    fn see(&self, see: See) {
        let Self { coverage, entry_exit_record: _ } = self;
        see_all(coverage.iter(), see);
    }
}

impl Subtable for MarkBasePosFormat1 {
    fn cut(&mut self, kept: Kept) -> bool {
        let classes = kept.marks(&mut self.mark_coverage, &mut self.mark_array);
        kept.rows(&mut self.base_coverage, &mut self.base_array.base_records, |_, base| {
            pick(&mut base.base_anchors, &classes);
            true
        }) && !classes.is_empty()
    }

    fn see(&self, see: See) {
        let Self { mark_coverage, base_coverage, mark_array: _, base_array: _ } = self;
        see_all(mark_coverage.iter().chain(base_coverage.iter()), see);
    }
}

impl Subtable for MarkLigPosFormat1 {
    fn cut(&mut self, kept: Kept) -> bool {
        let classes = kept.marks(&mut self.mark_coverage, &mut self.mark_array);
        kept.rows(&mut self.ligature_coverage, &mut self.ligature_array.ligature_attaches, |_, ligature| {
            for component in &mut ligature.component_records {
                pick(&mut component.ligature_anchors, &classes);
            }
            true
        }) && !classes.is_empty()
    }

    fn see(&self, see: See) {
        let Self { mark_coverage, ligature_coverage, mark_array: _, ligature_array: _ } = self;
        see_all(mark_coverage.iter().chain(ligature_coverage.iter()), see);
    }
}

impl Subtable for MarkMarkPosFormat1 {
    fn cut(&mut self, kept: Kept) -> bool {
        let classes = kept.marks(&mut self.mark1_coverage, &mut self.mark1_array);
        kept.rows(&mut self.mark2_coverage, &mut self.mark2_array.mark2_records, |_, mark| {
            pick(&mut mark.mark2_anchors, &classes);
            true
        }) && !classes.is_empty()
    }

    fn see(&self, see: See) {
        let Self { mark1_coverage, mark2_coverage, mark1_array: _, mark2_array: _ } = self;
        see_all(mark1_coverage.iter().chain(mark2_coverage.iter()), see);
    }
}

fn called(records: &[SequenceLookupRecord]) -> impl Iterator<Item = u16> {
    records.iter().map(|record| record.lookup_list_index)
}

/// Whether each class of a sequence still has a glyph.
fn filled(sequence: &[u16], left: &BTreeSet<u16>) -> bool {
    sequence.iter().all(|class| left.contains(class))
}

impl Subtable for SequenceContext {
    fn cut(&mut self, kept: Kept) -> bool {
        match self {
            Self::Format1(table) => kept.rows(&mut table.coverage, &mut table.seq_rule_sets, |_, set| {
                let Some(set) = set.as_mut() else { return false };
                set.seq_rules.retain(|rule| kept.has_all(&rule.input_sequence));
                !set.seq_rules.is_empty()
            }),
            Self::Format2(table) => {
                let covered = kept.covered(&mut table.coverage);
                let left = kept.classes(&mut table.class_def);
                let mut any = false;
                for (first, set) in table.class_seq_rule_sets.iter_mut().enumerate() {
                    if let Some(rules) = set.as_mut().map(|set| &mut set.class_seq_rules) {
                        let first = u16::try_from(first).is_ok_and(|first| left.contains(&first));
                        rules.retain(|rule| first && filled(&rule.input_sequence, &left));
                        if rules.is_empty() {
                            set.clear();
                        } else {
                            any = true;
                        }
                    }
                }
                covered && any
            }
            Self::Format3(table) => kept.places(&mut table.coverages),
        }
    }

    fn see(&self, see: See) {
        match self {
            Self::Format1(SequenceContextFormat1 { coverage, seq_rule_sets }) => {
                see_all(coverage.iter(), see);
                for rule in seq_rule_sets.iter().filter_map(|set| set.as_ref()).flat_map(|set| &set.seq_rules) {
                    let SequenceRule { input_sequence, seq_lookup_records: _ } = &**rule;
                    see_all(input_sequence.iter().copied(), see);
                }
            }
            Self::Format2(SequenceContextFormat2 { coverage, class_def, class_seq_rule_sets: _ }) => {
                see_all(coverage.iter().chain(class_def.iter().map(|(glyph, _)| glyph)), see);
            }
            Self::Format3(SequenceContextFormat3 { coverages, seq_lookup_records: _ }) => {
                see_all(coverages.iter().flat_map(|coverage| coverage.iter()), see);
            }
        }
    }

    fn calls(&self) -> Option<Vec<u16>> {
        Some(match self {
            Self::Format1(table) => {
                let rules = table.seq_rule_sets.iter().filter_map(|set| set.as_ref()).flat_map(|set| &set.seq_rules);
                rules.flat_map(|rule| called(&rule.seq_lookup_records)).collect()
            }
            Self::Format2(table) => {
                let rules = table.class_seq_rule_sets.iter().filter_map(|set| set.as_ref()).flat_map(|set| &set.class_seq_rules);
                rules.flat_map(|rule| called(&rule.seq_lookup_records)).collect()
            }
            Self::Format3(table) => called(&table.seq_lookup_records).collect(),
        })
    }
}

impl Subtable for ChainedSequenceContext {
    fn cut(&mut self, kept: Kept) -> bool {
        match self {
            Self::Format1(table) => kept.rows(&mut table.coverage, &mut table.chained_seq_rule_sets, |_, set| {
                let Some(set) = set.as_mut() else { return false };
                set.chained_seq_rules.retain(|rule| {
                    kept.has_all(&rule.backtrack_sequence) && kept.has_all(&rule.input_sequence) && kept.has_all(&rule.lookahead_sequence)
                });
                !set.chained_seq_rules.is_empty()
            }),
            Self::Format2(table) => {
                let covered = kept.covered(&mut table.coverage);
                let behind = kept.classes(&mut table.backtrack_class_def);
                let left = kept.classes(&mut table.input_class_def);
                let ahead = kept.classes(&mut table.lookahead_class_def);
                let mut any = false;
                for (first, set) in table.chained_class_seq_rule_sets.iter_mut().enumerate() {
                    if let Some(rules) = set.as_mut().map(|set| &mut set.chained_class_seq_rules) {
                        let first = u16::try_from(first).is_ok_and(|first| left.contains(&first));
                        rules.retain(|rule| {
                            first
                                && filled(&rule.backtrack_sequence, &behind)
                                && filled(&rule.input_sequence, &left)
                                && filled(&rule.lookahead_sequence, &ahead)
                        });
                        if rules.is_empty() {
                            set.clear();
                        } else {
                            any = true;
                        }
                    }
                }
                covered && any
            }
            Self::Format3(table) => {
                kept.places(table.backtrack_coverages.iter_mut().chain(&mut table.input_coverages).chain(&mut table.lookahead_coverages))
            }
        }
    }

    fn see(&self, see: See) {
        match self {
            Self::Format1(ChainedSequenceContextFormat1 { coverage, chained_seq_rule_sets }) => {
                see_all(coverage.iter(), see);
                for rule in chained_seq_rule_sets.iter().filter_map(|set| set.as_ref()).flat_map(|set| &set.chained_seq_rules) {
                    let ChainedSequenceRule { backtrack_sequence, input_sequence, lookahead_sequence, seq_lookup_records: _ } = &**rule;
                    see_all([backtrack_sequence, input_sequence, lookahead_sequence].into_iter().flatten().copied(), see);
                }
            }
            Self::Format2(ChainedSequenceContextFormat2 {
                coverage,
                backtrack_class_def,
                input_class_def,
                lookahead_class_def,
                chained_class_seq_rule_sets: _,
            }) => {
                see_all(coverage.iter(), see);
                for classes in [backtrack_class_def, input_class_def, lookahead_class_def] {
                    see_all(classes.iter().map(|(glyph, _)| glyph), see);
                }
            }
            Self::Format3(ChainedSequenceContextFormat3 { backtrack_coverages, input_coverages, lookahead_coverages, seq_lookup_records: _ }) => {
                for place in backtrack_coverages.iter().chain(input_coverages).chain(lookahead_coverages) {
                    see_all(place.iter(), see);
                }
            }
        }
    }

    fn calls(&self) -> Option<Vec<u16>> {
        Some(match self {
            Self::Format1(table) => {
                let rules = table.chained_seq_rule_sets.iter().filter_map(|set| set.as_ref()).flat_map(|set| &set.chained_seq_rules);
                rules.flat_map(|rule| called(&rule.seq_lookup_records)).collect()
            }
            Self::Format2(table) => {
                let rules = table.chained_class_seq_rule_sets.iter().filter_map(|set| set.as_ref()).flat_map(|set| &set.chained_class_seq_rules);
                rules.flat_map(|rule| called(&rule.seq_lookup_records)).collect()
            }
            Self::Format3(table) => called(&table.seq_lookup_records).collect(),
        })
    }
}

/// The class tables stay when empty: without glyph classes a shaper makes its own, and lookup
/// flags refer to the others.
fn cut_gdef(gdef: &mut Gdef, kept: Kept) {
    for classes in [gdef.glyph_class_def.as_mut(), gdef.mark_attach_class_def.as_mut()].into_iter().flatten() {
        kept.classes(classes);
    }
    if gdef.attach_list.as_mut().is_some_and(|list| !kept.rows(&mut list.coverage, &mut list.attach_points, |_, _| true)) {
        gdef.attach_list.clear();
    }
    if gdef.lig_caret_list.as_mut().is_some_and(|list| !kept.rows(&mut list.coverage, &mut list.lig_glyphs, |_, _| true)) {
        gdef.lig_caret_list.clear();
    }
    for set in gdef.mark_glyph_sets_def.as_mut().into_iter().flat_map(|sets| &mut sets.coverages) {
        kept.covered(set);
    }
}

fn see_gdef(gdef: &Gdef, see: See) {
    let Gdef { glyph_class_def, attach_list, lig_caret_list, mark_attach_class_def, mark_glyph_sets_def, item_var_store: _ } = gdef;
    for classes in [glyph_class_def.as_ref(), mark_attach_class_def.as_ref()].into_iter().flatten() {
        see_all(classes.iter().map(|(glyph, _)| glyph), see);
    }
    if let Some(AttachList { coverage, attach_points: _ }) = attach_list.as_ref() {
        see_all(coverage.iter(), see);
    }
    if let Some(LigCaretList { coverage, lig_glyphs: _ }) = lig_caret_list.as_ref() {
        see_all(coverage.iter(), see);
    }
    if let Some(MarkGlyphSets { coverages }) = mark_glyph_sets_def.as_ref() {
        see_all(coverages.iter().flat_map(|set| set.iter()), see);
    }
}
