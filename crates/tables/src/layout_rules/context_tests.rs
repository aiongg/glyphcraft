//! Contextual rules listed from `GSUB` tables built in code.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use write_fonts::tables::gdef::{Gdef, GlyphClassDef, MarkGlyphSets};
use write_fonts::tables::gsub::{
    Gsub, Ligature, LigatureSet, LigatureSubstFormat1, MultipleSubstFormat1, ReverseChainSingleSubstFormat1, Sequence, SingleSubst,
    SubstitutionChainContext, SubstitutionLookup,
};
use write_fonts::tables::layout::{
    ChainedClassSequenceRule, ChainedClassSequenceRuleSet, ChainedSequenceContext, ChainedSequenceRule, ChainedSequenceRuleSet, ClassDef,
    CoverageTable, Feature, FeatureList, FeatureRecord, LangSys, Lookup, LookupFlag, LookupList, Script, ScriptList, ScriptRecord,
    SequenceLookupRecord,
};
use write_fonts::types::{GlyphId16, Tag as WTag};

use super::context::{ContextRules, MAX_CONTEXT_WORK, context_rules};
use crate::sfnt::{Flavour, SfntFont};
use crate::{Result, TablesError};

/// Glyph ids by position; `n10` and on fill the font so that a class is not half of it.
const NAMES: [&str; 10] = [".notdef", "a", "b", "c", "d", "e", "f", "x", "c.alt", "acutecomb"];
const GLYPHS: usize = 40;

fn names() -> Vec<String> {
    (0..GLYPHS).map(|i| NAMES.get(i).map_or_else(|| format!("n{i}"), |n| n.to_string())).collect()
}

fn g(name: &str) -> GlyphId16 {
    GlyphId16::new(names().iter().position(|n| n == name).unwrap() as u16)
}

fn cov(list: &[&str]) -> CoverageTable {
    list.iter().map(|n| g(n)).collect()
}

fn classes(list: &[(&str, u16)]) -> ClassDef {
    list.iter().map(|(n, c)| (g(n), *c)).collect()
}

fn single(from: &str, to: &str) -> SubstitutionLookup {
    SubstitutionLookup::Single(Lookup::new(LookupFlag::empty(), vec![SingleSubst::format_2(cov(&[from]), vec![g(to)])]))
}

fn chain(flag: LookupFlag, subtables: Vec<ChainedSequenceContext>) -> SubstitutionLookup {
    SubstitutionLookup::ChainContextual(Lookup::new(flag, subtables.into_iter().map(SubstitutionChainContext::from).collect()))
}

fn call(position: u16, lookup: u16) -> SequenceLookupRecord {
    SequenceLookupRecord::new(position, lookup)
}

/// A font whose `calt` uses the lookups numbered `used`.
fn font(lookups: Vec<SubstitutionLookup>, used: Vec<u16>) -> SfntFont {
    let features = FeatureList::new(vec![FeatureRecord::new(WTag::new(b"calt"), Feature::new(None, used))]);
    let scripts = ScriptList::new(vec![ScriptRecord::new(WTag::new(b"DFLT"), Script::new(Some(LangSys::new(vec![0])), vec![]))]);
    let mut font = SfntFont::new(Flavour::TrueType);
    font.insert(*b"GSUB", write_fonts::dump_table(&Gsub::new(scripts, features, LookupList::new(lookups))).unwrap());
    font
}

/// A font whose `calt` uses the first lookup.
fn font_of(lookups: Vec<SubstitutionLookup>) -> SfntFont {
    font(lookups, vec![0])
}

fn list(font: &SfntFont) -> Result<ContextRules> {
    context_rules(font, &names(), &mut { MAX_CONTEXT_WORK })
}

/// The rules of one glyph, lookup after lookup.
fn rules(font: &SfntFont, glyph: &str) -> Vec<String> {
    list(font).unwrap().remove(glyph).unwrap_or_default().concat()
}

#[test]
fn one_rule_reads_the_same_in_every_format() {
    // x c' d' f, the c becoming c.alt.
    let glyphs = ChainedSequenceContext::format_1(
        cov(&["c"]),
        vec![Some(ChainedSequenceRuleSet::new(vec![ChainedSequenceRule::new(vec![g("x")], vec![g("d")], vec![g("f")], vec![call(0, 1)])]))],
    );
    let by_class = ChainedSequenceContext::format_2(
        cov(&["c"]),
        classes(&[("x", 1)]),
        classes(&[("c", 2), ("d", 1)]),
        classes(&[("f", 3)]),
        vec![None, None, Some(ChainedClassSequenceRuleSet::new(vec![ChainedClassSequenceRule::new(vec![1], vec![1], vec![3], vec![call(0, 1)])]))],
    );
    // Here the called lookup has another number.
    let by_coverage = ChainedSequenceContext::format_3(vec![cov(&["x"])], vec![cov(&["c"]), cov(&["d"])], vec![cov(&["f"])], vec![call(0, 2)]);
    let flag = LookupFlag::empty();
    let fonts = [
        font(vec![chain(flag, vec![glyphs]), single("c", "c.alt")], vec![0]),
        font(vec![chain(flag, vec![by_class]), single("c", "c.alt")], vec![0]),
        font(vec![single("a", "b"), chain(flag, vec![by_coverage]), single("c", "c.alt")], vec![1]),
    ];
    for font in &fonts {
        assert_eq!(rules(font, "c"), ["calt: x c' d' f -> 1: c -> c.alt"]);
        assert_eq!(list(font).unwrap().len(), 1);
    }
}

#[test]
fn a_rule_stands_under_each_glyph_it_can_start_at_in_the_order_tried() {
    let ignore = ChainedSequenceContext::format_3(vec![cov(&["b", "a"])], vec![cov(&["c", "d"])], vec![], vec![]);
    let change = ChainedSequenceContext::format_3(vec![], vec![cov(&["c", "d"])], vec![], vec![call(0, 1)]);
    let font = font(vec![chain(LookupFlag::empty(), vec![ignore, change]), single("c", "c.alt")], vec![0]);
    assert_eq!(rules(&font, "c"), ["calt: [a b] c' -> no change", "calt: c' -> 1: c -> c.alt"]);
    assert_eq!(rules(&font, "d"), ["calt: [a b] d' -> no change", "calt: d' -> no change"]);
}

#[test]
fn class_zero_reads_as_the_glyphs_it_leaves_out() {
    let rule = ChainedSequenceContext::format_2(
        cov(&["c"]),
        classes(&[("x", 1), ("f", 2)]),
        classes(&[("c", 1)]),
        classes(&[]),
        vec![None, Some(ChainedClassSequenceRuleSet::new(vec![ChainedClassSequenceRule::new(vec![0], vec![], vec![0], vec![call(0, 1)])]))],
    );
    let font = font(vec![chain(LookupFlag::empty(), vec![rule]), single("c", "c.alt")], vec![0]);
    assert_eq!(rules(&font, "c"), ["calt: <any but f x> c' <any glyph> -> 1: c -> c.alt"]);
}

#[test]
fn a_lookup_that_adds_glyphs_leaves_later_actions_any_of_them() {
    // c becomes a b, then position 2 (the b, not the d) is replaced.
    let split = SubstitutionLookup::Multiple(Lookup::new(
        LookupFlag::empty(),
        vec![MultipleSubstFormat1::new(cov(&["c"]), vec![Sequence::new(vec![g("a"), g("b")])])],
    ));
    let rule = ChainedSequenceContext::format_3(vec![], vec![cov(&["c"]), cov(&["d"])], vec![], vec![call(0, 1), call(1, 2)]);
    let font = font(vec![chain(LookupFlag::empty(), vec![rule]), split, single("b", "e")], vec![0]);
    assert_eq!(rules(&font, "c"), ["calt: c' d' -> 1: c -> a b; 2: b -> e"]);
}

#[test]
fn reverse_rules_and_the_marks_a_lookup_passes_over_are_shown() {
    let reverse = SubstitutionLookup::Reverse(Lookup::new(
        LookupFlag::empty(),
        vec![ReverseChainSingleSubstFormat1::new(cov(&["c"]), vec![cov(&["x"])], vec![cov(&["f"])], vec![g("c.alt")])],
    ));
    assert_eq!(rules(&font(vec![reverse], vec![0]), "c"), ["calt: reverse x c' f -> 1: c -> c.alt"]);

    // The mark is passed over, so no rule starts at it.
    let rule = || ChainedSequenceContext::format_3(vec![], vec![cov(&["c", "acutecomb"])], vec![cov(&["f"])], vec![call(0, 1)]);
    let mut marks = font(vec![chain(LookupFlag::IGNORE_MARKS, vec![rule()]), single("c", "c.alt")], vec![0]);
    let gdef =
        Gdef::new(Some([(g("c"), GlyphClassDef::Base as u16), (g("acutecomb"), GlyphClassDef::Mark as u16)].into_iter().collect()), None, None, None);
    marks.insert(*b"GDEF", write_fonts::dump_table(&gdef).unwrap());
    assert_eq!(rules(&marks, "c"), ["calt: c' f {passing over marks} -> 1: c -> c.alt"]);
    assert!(rules(&marks, "acutecomb").is_empty());

    // A filtering set keeps the marks it names.
    let mut lookup = Lookup::new(LookupFlag::USE_MARK_FILTERING_SET, vec![SubstitutionChainContext::from(rule())]);
    lookup.mark_filtering_set = Some(0);
    let mut filtered = font(vec![SubstitutionLookup::ChainContextual(lookup), single("c", "c.alt")], vec![0]);
    let mut gdef = gdef;
    gdef.mark_glyph_sets_def = Some(MarkGlyphSets::new(vec![cov(&["acutecomb"])])).into();
    filtered.insert(*b"GDEF", write_fonts::dump_table(&gdef).unwrap());
    assert_eq!(rules(&filtered, "acutecomb"), ["calt: acutecomb' f {passing over marks but [acutecomb]} -> no change"]);
}

#[test]
fn lookups_that_call_each_other_end() {
    let calls = |lookup: u16| ChainedSequenceContext::format_3(vec![], vec![cov(&["c"])], vec![cov(&["f"])], vec![call(0, lookup)]);
    let flag = LookupFlag::empty();
    let font = font(vec![chain(flag, vec![calls(1)]), chain(flag, vec![calls(0)])], vec![0]);
    assert_eq!(rules(&font, "c"), ["calt: c' f -> 1: (c' f -> 1: (the lookup 1 out again))"]);
    // Which lookup starts again is another behaviour.
    let other = font_of(vec![chain(flag, vec![calls(1)]), chain(flag, vec![calls(1)])]);
    assert_eq!(rules(&other, "c"), ["calt: c' f -> 1: (c' f -> 1: (this lookup again))"]);
}

#[test]
fn lookups_nested_too_deeply_are_refused() {
    let nested = |depth: u16| {
        let calls = (1..=depth)
            .map(|next| chain(LookupFlag::empty(), vec![ChainedSequenceContext::format_3(vec![], vec![cov(&["c"])], vec![], vec![call(0, next)])]));
        font_of(calls.chain([single("c", "c.alt")]).collect())
    };
    assert!(rules(&nested(16), "c")[0].contains("c -> c.alt"));
    assert!(matches!(list(&nested(17)), Err(TablesError::TooLarge { limit: 16, .. })));
}

/// `c` and the glyphs of each entry become its last glyph.
fn ligatures(flag: LookupFlag, list: &[&[&str]]) -> SubstitutionLookup {
    let set = list.iter().map(|names| {
        let (to, rest) = names.split_last().unwrap();
        Ligature::new(g(to), rest.iter().map(|n| g(n)).collect())
    });
    SubstitutionLookup::Ligature(Lookup::new(flag, vec![LigatureSubstFormat1::new(cov(&["c"]), vec![LigatureSet::new(set.collect())])]))
}

#[test]
fn a_called_ligature_lookup_lists_the_ligatures_the_rule_can_reach() {
    let flag = LookupFlag::empty();
    let with = |called: SubstitutionLookup| {
        let rule = ChainedSequenceContext::format_3(vec![], vec![cov(&["c"]), cov(&["d"])], vec![cov(&["f"])], vec![call(0, 1)]);
        rules(&font_of(vec![chain(flag, vec![rule]), called]), "c")
    };
    // Lookups that rules share hold the ligatures of the others: `c e`, and `c d e` where an f follows.
    let own = with(ligatures(flag, &[&["d", "x"]]));
    assert_eq!(own, ["calt: c' d' f -> 1: c d -> x"]);
    assert_eq!(with(ligatures(flag, &[&["e", "a"], &["d", "e", "b"], &["d", "x"]])), own);
    // The first ligature that matches is made: `c d` before `c d f` leaves the longer one out.
    assert_eq!(with(ligatures(flag, &[&["d", "x"], &["d", "f", "b"]])), own);
    assert_eq!(with(ligatures(flag, &[&["d", "f", "b"], &["d", "x"]])), ["calt: c' d' f -> 1: c d -> x, c d f -> b"]);
    // Where only the ligature passes over marks, its glyphs can stand further on.
    let far = with(ligatures(LookupFlag::IGNORE_MARKS, &[&["f", "b"]]));
    assert_eq!(far, ["calt: c' d' f -> 1: c f -> b {passing over marks}"]);
}

#[test]
fn listing_stops_at_the_work_limit() {
    // Fifteen lookups, a depth that is still listed, each calling the next one many times: 60 to the 15th rules.
    let mut lookups: Vec<SubstitutionLookup> = (1..=15)
        .map(|next| {
            let calls = vec![call(0, next); 60];
            chain(LookupFlag::empty(), vec![ChainedSequenceContext::format_3(vec![], vec![cov(&["c"])], vec![], calls)])
        })
        .collect();
    lookups.push(single("c", "c.alt"));
    let mut work = 100_000;
    let result = context_rules(&font(lookups, vec![0]), &names(), &mut work);
    assert!(matches!(result, Err(TablesError::TooLarge { .. })), "{result:?}");
    assert_eq!(work, 0);
}
