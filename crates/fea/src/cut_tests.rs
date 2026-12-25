#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]
//! A font cut from the full one shapes the text of its glyphs as the full font does.

use std::sync::Arc;

use fea_rs::GlyphMap;
use fea_rs::compile::{Compilation, NopFeatureProvider, NopVariationInfo, Opts};
use write_fonts_052::tables::cmap::Cmap;
use write_fonts_052::tables::gdef::Gdef;
use write_fonts_052::tables::gpos::{Gpos, PairPos, PositionLookup};
use write_fonts_052::tables::gsub::{ExtensionSubstFormat1, ExtensionSubtable, Gsub, SingleSubst, SubstitutionLookup};
use write_fonts_052::tables::head::Head;
use write_fonts_052::tables::hhea::Hhea;
use write_fonts_052::tables::hmtx::{Hmtx, LongMetric};
use write_fonts_052::tables::layout::{
    ChainedClassSequenceRule, ChainedClassSequenceRuleSet, ChainedSequenceContext, ChainedSequenceRule, ChainedSequenceRuleSet, ClassDef,
    ClassSequenceRule, ClassSequenceRuleSet, ConditionSet, CoverageTable, Feature, FeatureRecord, FeatureTableSubstitution,
    FeatureTableSubstitutionRecord, FeatureVariationRecord, FeatureVariations, Lookup, LookupFlag, SequenceContext, SequenceLookupRecord,
    SequenceRule, SequenceRuleSet,
};
use write_fonts_052::tables::maxp::Maxp;
use write_fonts_052::{FontBuilder, dump_table};

use crate::cut::{check, cut};
use crate::{GlyphId16, Tag};

const KEPT: &str = ".notdef a b c d f i a.sc c.sc acute";
const LEFT_OUT: &str = "b.sc f_i grave a.x";
/// The text shaped for a piece of code: every string of up to four glyphs of six, first those the
/// code names.
const LETTERS: usize = 6;

fn names() -> Vec<&'static str> {
    KEPT.split(' ').chain(LEFT_OUT.split(' ')).collect()
}

fn kept() -> usize {
    KEPT.split(' ').count()
}

fn glyph(name: &str) -> GlyphId16 {
    GlyphId16::new(names().iter().position(|n| *n == name).unwrap() as u16)
}

/// The letter that is typed for a glyph.
fn letter(id: usize) -> char {
    let name = names()[id];
    match name {
        "acute" => '\u{301}',
        "grave" => '\u{300}',
        _ if name.len() == 1 => name.chars().next().unwrap(),
        _ => char::from_u32(0xE000 + id as u32).unwrap(),
    }
}

fn full(code: &str) -> Compilation {
    let map = GlyphMap::new(names()).unwrap();
    let text: Arc<str> = code.into();
    let read = move |_: &std::path::Path| Ok(text.clone());
    let (tree, parsed) = fea_rs::parse::parse_root("features.fea".into(), Some(&map), Box::new(read)).unwrap();
    assert!(!parsed.has_errors(), "{code}: {parsed:?}");
    match fea_rs::compile::compile::<NopVariationInfo, NopFeatureProvider>(&tree, &map, None, None, Opts::new()) {
        Ok((compiled, _)) => compiled,
        Err(why) => panic!("{code}: {why:?}"),
    }
}

/// The font of `glyphs` glyphs, the advances of which differ.
fn font(glyphs: usize, gsub: Option<&Gsub>, gpos: Option<&Gpos>, gdef: Option<&Gdef>) -> harfrust::Font {
    let mut font = FontBuilder::new();
    font.add_table(&Head { units_per_em: 1000, ..Head::default() }).unwrap();
    font.add_table(&Maxp::new(glyphs as u16)).unwrap();
    font.add_table(&Hhea { number_of_h_metrics: glyphs as u16, ..Hhea::default() }).unwrap();
    font.add_table(&Hmtx::new((0..glyphs).map(|id| LongMetric::new(500 + 10 * id as u16, 0)).collect(), Vec::new())).unwrap();
    font.add_table(&Cmap::from_mappings((1..glyphs).map(|id| (letter(id), GlyphId16::new(id as u16).into()))).unwrap()).unwrap();
    if let Some(gsub) = gsub {
        font.add_raw(Tag::new(b"GSUB"), dump_table(gsub).unwrap());
    }
    if let Some(gpos) = gpos {
        font.add_raw(Tag::new(b"GPOS"), dump_table(gpos).unwrap());
    }
    if let Some(gdef) = gdef {
        font.add_raw(Tag::new(b"GDEF"), dump_table(gdef).unwrap());
    }
    let bytes: Arc<dyn AsRef<[u8]> + Send + Sync> = Arc::new(font.build());
    harfrust::Font::new(read_fonts::model::Blob::Shared(bytes), 0).unwrap()
}

/// A font with every feature of its tables on, for one language.
struct Shaper {
    font: harfrust::Font,
    plan: harfrust::ShapePlan,
    language: Option<harfrust::Language>,
    features: Vec<harfrust::Feature>,
}

impl Shaper {
    fn new(font: harfrust::Font, tags: &[Tag], language: Option<&str>) -> Self {
        let features: Vec<_> = tags.iter().map(|tag| harfrust::Feature::new(*tag, 1, ..)).collect();
        let language = language.and_then(harfrust::Language::new);
        let script = harfrust::Script::from_iso15924_tag(Tag::new(b"Latn"));
        let plan = harfrust::ShapePlan::new(&font, harfrust::Direction::LeftToRight, script, language.as_ref(), &features);
        Self { font, plan, language, features }
    }

    /// Glyph id, cluster, advance and offsets of each glyph.
    fn shape(&self, text: &str) -> Vec<[i64; 6]> {
        let mut buffer = harfrust::Buffer::new();
        buffer.push_str(text);
        buffer.set_direction(harfrust::Direction::LeftToRight);
        buffer.set_script(harfrust::Script::from_iso15924_tag(Tag::new(b"Latn")));
        buffer.set_language(self.language.clone());
        let options = harfrust::ShapeOptions::new().plan(Some(&self.plan)).features(&self.features);
        harfrust::shape(&harfrust::ShaperFont::new(&self.font), &mut buffer, options).unwrap();
        let glyphs = buffer.glyph_infos().iter().zip(buffer.glyph_positions());
        glyphs
            .map(|(info, at)| {
                [info.glyph_id.into(), info.cluster.into(), at.x_advance.into(), at.y_advance.into(), at.x_offset.into(), at.y_offset.into()]
            })
            .collect()
    }
}

/// How many texts were compared, and how many of them the features change.
#[derive(Debug, Default)]
struct Compared {
    texts: usize,
    changed: usize,
    /// The first text the fonts differ on, if any.
    different: Option<String>,
}

/// The full font's lookups in order up to `end`, for the glyphs a text passes through.
fn up_to(gsub: &Gsub, end: usize) -> Gsub {
    let mut gsub = gsub.clone();
    for record in &mut gsub.feature_list.feature_records {
        record.feature.lookup_list_indices.retain(|&lookup| usize::from(lookup) < end);
    }
    gsub
}

fn texts(code: &str) -> Vec<String> {
    let words: Vec<&str> = code.split(|c: char| !(c.is_ascii_alphanumeric() || "._".contains(c))).collect();
    let mut ids: Vec<usize> = (1..kept()).collect();
    ids.sort_by_key(|&id| !words.contains(&names()[id]));
    let letters: Vec<char> = ids.into_iter().take(LETTERS).map(letter).collect();
    let mut all = vec![String::new()];
    let mut start = 0;
    for _ in 0..4 {
        let end = all.len();
        for i in start..end {
            all.extend(letters.iter().map(|c| format!("{}{c}", all[i])).collect::<Vec<_>>());
        }
        start = end;
    }
    all
}

/// Every short text of the glyphs `code` names.
fn compare(code: &str) -> Compared {
    let Compilation { gsub, gpos, gdef, .. } = full(code);
    compare_tables(code, gsub, gpos, gdef)
}

/// Shapes every short text of the glyphs in `code` with the full tables and the cut ones, but
/// those the full ones turn into a left-out glyph on the way.
fn compare_tables(code: &str, gsub: Option<Gsub>, gpos: Option<Gpos>, gdef: Option<Gdef>) -> Compared {
    let (mut small_gsub, mut small_gpos, mut small_gdef) = (gsub.clone(), gpos.clone(), gdef.clone());
    cut(kept(), &mut small_gsub, &mut small_gpos, &mut small_gdef).unwrap_or_else(|why| panic!("{code}: {why}"));
    let lists = [gsub.as_ref().map(|t| &t.feature_list), gpos.as_ref().map(|t| &t.feature_list)];
    let tags: Vec<Tag> = lists.into_iter().flatten().flat_map(|list| &list.feature_records).map(|record| record.feature_tag).collect();
    let all = names().len();
    let mut compared = Compared::default();
    for language in [None, Some("tr")] {
        let small = Shaper::new(font(kept(), small_gsub.as_ref(), small_gpos.as_ref(), small_gdef.as_ref()), &tags, language);
        let plain = Shaper::new(font(kept(), None, None, small_gdef.as_ref()), &[], language);
        let whole = Shaper::new(font(all, gsub.as_ref(), gpos.as_ref(), gdef.as_ref()), &tags, language);
        let ends = gsub.iter().flat_map(|gsub| (1..=gsub.lookup_list.lookups.len()).map(|end| up_to(gsub, end)));
        let steps: Vec<Shaper> = ends.map(|gsub| Shaper::new(font(all, Some(&gsub), None, gdef.as_ref()), &tags, language)).collect();
        for text in texts(code) {
            let got = small.shape(&text);
            assert!(got.iter().all(|glyph| glyph[0] < kept() as i64), "{code}: {text:?}: {got:?}");
            if steps.iter().any(|step| step.shape(&text).iter().any(|glyph| glyph[0] >= kept() as i64)) {
                continue;
            }
            let want = whole.shape(&text);
            if got != want && compared.different.is_none() {
                compared.different = Some(format!("{text:?} in {language:?}: {got:?} is not {want:?}"));
            }
            compared.texts += 1;
            compared.changed += usize::from(got != plain.shape(&text));
        }
    }
    compared
}

const MARKS: &str = "markClass acute <anchor 10 20> @TOP; markClass grave <anchor 30 40> @LOW; ";

fn cases() -> Vec<String> {
    let marks = |code: &str| format!("{MARKS}{code}");
    let mut cases: Vec<String> = [
        // Classes and ligatures.
        "@lc = [a b c]; @sc = [a.sc b.sc c.sc]; feature smcp { sub @lc by @sc; } smcp;",
        "feature liga { sub f i by f_i; sub a c by c.sc; } liga;",
        "feature liga { sub f i a by f_i; sub f i by c; sub f b.sc by d; } liga;",
        "feature ss01 { sub a from [a.sc b.sc c]; sub b from [b.sc]; } ss01;",
        "feature aalt { feature smcp; feature ss01; } aalt; feature smcp { sub a by a.sc; sub b by b.sc; } smcp; feature ss01 { sub a by c; } ss01;",
        // Lookups that keep apart what the left-out rule held apart.
        "feature ss01 { sub f i by f_i; sub a by b; sub b by c d; } ss01;",
        "feature ss01 { lookup l { sub a by b; } l; lookup m { sub f i by f_i; } m; lookup n { sub b by c; } n; } ss01;",
        "feature ss01 { sub f by f_i i; sub b by NULL; sub a by b; } ss01;",
        // A flag set in a block that has nothing left.
        "feature ss01 { lookup l { lookupflag IgnoreMarks; sub f i by f_i; } l; sub a c by c.sc; sub acute by acute; } ss01;",
        // What stops other rules.
        "feature calt { ignore sub a' b.sc; ignore sub a' [b b.sc]; sub a' by a.sc; } calt;",
        "feature calt { ignore sub b.sc a'; ignore sub a' b b.sc; sub a' b by c; } calt;",
        "feature calt { sub a' b by b.sc; sub a' by c; } calt;",
        "feature calt { sub a' b by a.x; sub a' [c b.sc] by d; sub a' by c; } calt;",
        "feature rclt { rsub a' b by a.x; rsub [a c]' b by [a.x d]; rsub a' by c; } rclt;",
        "feature rclt { rsub [a b]' [c b.sc] by [c b.sc]; } rclt; feature ss01 { sub b by d; } ss01;",
        // Contextual rules that call lookups, one of them with nothing left.
        "lookup x { sub a by a.x; } x; lookup y { sub b by d; } y; feature calt { sub a' lookup x b' lookup y; sub a' lookup y c; sub b' lookup y; } calt;",
        "lookup y { sub b by d; sub a by c; } y; feature calt { sub a' lookup y a b; sub a' lookup y b.sc; sub a' lookup y [b b.sc] c; \
         sub a b' lookup y c; sub a a.x b' lookup y; ignore sub b a'; sub a' lookup y; sub b' lookup y; } calt;",
        // Class forms: many rules over the same classes.
        "@x = [a b b.sc]; @y = [c a.x]; @z = [f_i]; lookup y { sub [a b c] by [d c a]; } y; \
         feature calt { sub @x' lookup y @x @y; sub @x' lookup y @y @x; sub @x' lookup y @y @y; sub @y' lookup y @x @x; sub @y' lookup y @z; \
         sub @x' lookup y @z @y; sub @x' lookup y @x @z; } calt;",
        // A step on the way through a left-out glyph.
        "feature ss01 { lookup l { sub a by a.x; } l; lookup m { sub a.x by b; sub b by c; } m; } ss01;",
        // A language that has a record of its own only by a rule that goes.
        "languagesystem latn dflt; feature liga { sub f i by c.sc; } liga; feature locl { script latn; language TRK; sub a by b.sc; } locl;",
        "languagesystem latn dflt; feature liga { sub f i by c.sc; } liga; feature locl { script latn; language TRK exclude_dflt; sub a by b.sc; } locl; \
         feature ss01 { sub a by c; script latn; language TRK; sub b by d; } ss01;",
        // Kerning.
        "feature kern { pos a b -30; pos a b.sc -40; pos b.sc a -50; pos b c 20; enum pos [a b.sc] [c grave] 15; } kern;",
        "feature kern { pos [a b] [b.sc] -10; pos [a b] [c b.sc] -20; pos [c b.sc] [a b] 30; pos b.sc [a] 5; } kern;",
        "feature kern { pos [a b] [f_i b.sc] -10; subtable; pos [a b] [c d] -50; subtable; pos [a d a.x] [a b] 70; } kern;",
        "feature kern { pos [a b.sc] <1 2 3 4> [b f_i] <5 0 6 0>; pos [b f_i] <1 0 3 0> [a b] <0 0 9 0>; pos a <1 2 3 4> b.sc <5 6 7 8>; pos a c 5; } kern;",
        "feature cpsp { pos [a b.sc] <1 0 2 0>; pos b 7; pos c <0 3 0 0>; pos b.sc 7; } cpsp;",
        "lookup k { pos a 30; pos c 40; } k; feature kern { ignore pos a' b.sc; ignore pos a' [b b.sc]; pos a' lookup k [c b.sc]; pos c' 10 f_i; pos c' 11 a; } kern;",
        "feature curs { pos cursive a <anchor 1 2> <anchor 3 4>; pos cursive b.sc <anchor 5 6> <anchor 7 8>; pos cursive b <anchor NULL> <anchor 9 9>; } curs;",
        "feature vkrn { pos cursive a <anchor 1 2> <anchor 3 4>; } vkrn;",
    ]
    .map(String::from)
    .into();
    cases.extend([
        marks("feature mark { pos base [a b.sc] <anchor 100 200> mark @TOP <anchor 100 0> mark @LOW; pos base b <anchor 50 0> mark @LOW; } mark;"),
        marks("feature mark { pos base a <anchor 100 0> mark @LOW <anchor 100 200> mark @TOP; } mark; feature ss01 { sub b by a acute; sub c by b acute; } ss01;"),
        marks("feature mark { pos ligature [f_i c] <anchor 100 200> mark @TOP <anchor 1 1> mark @LOW ligComponent <anchor 200 200> mark @TOP; } mark; \
               feature liga { sub a b by c; sub f i by f_i; } liga;"),
        marks("feature mkmk { pos mark acute <anchor 5 6> mark @TOP <anchor 7 8> mark @LOW; pos mark grave <anchor 5 6> mark @TOP; } mkmk;"),
        marks("feature mkmk { lookupflag MarkAttachmentType [grave]; pos mark acute <anchor 5 6> mark @TOP; } mkmk; \
               feature liga { lookupflag UseMarkFilteringSet [grave]; sub a b by c; lookupflag UseMarkFilteringSet [acute grave]; sub b a by d; } liga;"),
        marks("table GDEF { GlyphClassDef [a b b.sc], [f_i], [acute grave], ; LigatureCaretByPos f_i 100; LigatureCaretByPos c 200; Attach f_i 1; \
               } GDEF; feature mark { pos base [a b.sc] <anchor 100 200> mark @TOP; } mark; feature liga { lookupflag IgnoreMarks; sub a b by c; } liga;"),
    ]);
    cases
}

#[test]
fn a_cut_font_shapes_its_glyphs_as_the_full_one() {
    let mut wrong = Vec::new();
    for code in cases() {
        let compared = compare(&code);
        // Code no text shows at work proves nothing.
        if compared.changed < 100 || compared.different.is_some() {
            wrong.push(format!("{code}: {compared:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The glyph and class forms of contextual rules, which fea-rs chooses only when they are smaller.
#[test]
fn every_form_of_a_contextual_rule_is_cut() {
    let code = "lookup y { sub [a b c] by [d c a]; } y; feature calt { sub a' lookup y b; } calt;";
    let on = |place: u16| vec![SequenceLookupRecord::new(place, 0)];
    let ids = |list: &str| list.split_whitespace().map(glyph).collect::<Vec<_>>();
    let cover = |list: &str| ids(list).into_iter().collect::<CoverageTable>();
    let classes = |list: &[(&str, u16)]| list.iter().map(|&(name, class)| (glyph(name), class)).collect::<ClassDef>();
    let of = || classes(&[("a", 1), ("b.sc", 1), ("b", 2), ("c", 3), ("grave", 4), ("f_i", 5)]);
    let rule = |input: &str, records| SequenceRule::new(ids(input), records);
    let class_rule = |input: &[u16], records| ClassSequenceRule::new(input.to_vec(), records);
    let chain = |behind: &str, input: &str, ahead: &str, records| ChainedSequenceRule::new(ids(behind), ids(input), ids(ahead), records);
    let class_chain = |behind: &[u16], input: &[u16], ahead: &[u16], records| {
        ChainedClassSequenceRule::new(behind.to_vec(), input.to_vec(), ahead.to_vec(), records)
    };
    let forms = [
        SubstitutionLookup::Contextual(Lookup::new(
            LookupFlag::empty(),
            vec![
                SequenceContext::format_1(
                    cover("a b b.sc"),
                    vec![
                        Some(SequenceRuleSet::new(vec![rule("b.sc", on(0)), rule("b", vec![]), rule("c", on(1)), rule("", on(0))])),
                        Some(SequenceRuleSet::new(vec![rule("grave a", on(0))])),
                        Some(SequenceRuleSet::new(vec![rule("a", on(1))])),
                    ],
                )
                .into(),
            ],
        )),
        SubstitutionLookup::Contextual(Lookup::new(
            LookupFlag::empty(),
            vec![
                SequenceContext::format_2(
                    cover("a b b.sc f_i"),
                    of(),
                    vec![
                        None,
                        Some(ClassSequenceRuleSet::new(vec![
                            class_rule(&[4], on(0)),
                            class_rule(&[2], vec![]),
                            class_rule(&[3, 0], on(1)),
                            class_rule(&[1], on(0)),
                        ])),
                        Some(ClassSequenceRuleSet::new(vec![class_rule(&[4], on(0)), class_rule(&[3], on(0))])),
                        None,
                        None,
                        Some(ClassSequenceRuleSet::new(vec![class_rule(&[1], on(1))])),
                    ],
                )
                .into(),
            ],
        )),
        SubstitutionLookup::ChainContextual(Lookup::new(
            LookupFlag::empty(),
            vec![
                ChainedSequenceContext::format_1(
                    cover("a b b.sc"),
                    vec![
                        Some(ChainedSequenceRuleSet::new(vec![
                            chain("b.sc", "", "", on(0)),
                            chain("c", "", "", vec![]),
                            chain("", "b", "grave", on(0)),
                            chain("", "b", "c", on(1)),
                            chain("a", "", "b", on(0)),
                        ])),
                        Some(ChainedSequenceRuleSet::new(vec![chain("a", "f_i", "", on(0))])),
                        None,
                    ],
                )
                .into(),
            ],
        )),
        SubstitutionLookup::ChainContextual(Lookup::new(
            LookupFlag::empty(),
            vec![
                ChainedSequenceContext::format_2(
                    cover("a b b.sc f_i"),
                    classes(&[("c", 1), ("a.x", 2)]),
                    of(),
                    classes(&[("a", 1), ("b.sc", 1), ("grave", 2)]),
                    vec![
                        None,
                        Some(ChainedClassSequenceRuleSet::new(vec![
                            class_chain(&[2], &[], &[], on(0)),
                            class_chain(&[1], &[], &[], vec![]),
                            class_chain(&[], &[2], &[2], on(0)),
                            class_chain(&[], &[2], &[1], on(1)),
                            class_chain(&[0], &[1], &[0], on(0)),
                        ])),
                        Some(ChainedClassSequenceRuleSet::new(vec![class_chain(&[], &[4], &[], on(0)), class_chain(&[], &[], &[2], on(0))])),
                    ],
                )
                .into(),
            ],
        )),
    ];
    for form in forms {
        let Compilation { mut gsub, gdef, .. } = full(code);
        gsub.as_mut().unwrap().lookup_list.lookups[1] = form.into();
        assert!(check(kept(), gsub.as_ref(), None, None).is_err());
        let whole = format!("{:?}", gsub.as_ref().unwrap().lookup_list.lookups[1]);
        let compared = compare_tables("a b c d f", gsub, None, gdef);
        assert!(compared.changed > 40 && compared.different.is_none(), "{compared:?}: {whole}");
    }
}

#[test]
fn alternates_move_up_and_a_reverse_rule_without_its_result_still_stops_others() {
    let code = "feature ss01 { sub a from [b.sc a.sc c]; } ss01; \
                feature rclt { rsub a' b by a.x; rsub [a c]' by [d a]; rsub b' c by a.x; } rclt;";
    let Compilation { mut gsub, .. } = full(code);
    cut(kept(), &mut gsub, &mut None, &mut None).unwrap();
    let mut seen = 0;
    for lookup in &gsub.unwrap().lookup_list.lookups {
        match &**lookup {
            SubstitutionLookup::Alternate(l) => {
                assert_eq!(l.subtables[0].alternate_sets[0].alternate_glyph_ids, [glyph("a.sc"), glyph("c")]);
                seen += 1;
            }
            SubstitutionLookup::Reverse(l) => {
                let results: Vec<_> = l.subtables.iter().map(|table| table.substitute_glyph_ids.clone()).collect();
                assert_eq!(results, [vec![glyph("a")], vec![glyph("d"), glyph("a")]]);
                seen += 1;
            }
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(seen, 2);
}

#[test]
fn a_class_pair_subtable_stays_while_a_first_glyph_does() {
    let Compilation { mut gpos, .. } =
        full("feature kern { pos [a b] [f_i b.sc] -10; subtable; pos [f_i b.sc] [a b] -20; subtable; pos [a b] [c d] -50; } kern;");
    cut(kept(), &mut None, &mut gpos, &mut None).unwrap();
    let gpos = gpos.unwrap();
    let PositionLookup::Pair(pairs) = &*gpos.lookup_list.lookups[0] else { panic!("{gpos:?}") };
    let sizes = |table: &PairPos| match table {
        PairPos::Format1(_) => panic!("{table:?}"),
        PairPos::Format2(table) => (table.class1_records.len(), table.class1_records[0].class2_records.len()),
    };
    assert_eq!(pairs.subtables.iter().map(|table| sizes(table)).collect::<Vec<_>>(), [(1, 1), (1, 2)]);
}

#[test]
fn what_is_left_empty_stays_where_others_number_it_and_reads_back() {
    use read_fonts::FontRead;
    let code = format!(
        "{MARKS}languagesystem latn dflt; feature liga {{ sub f i by c.sc; }} liga; feature locl {{ script latn; language TRK; sub a by b.sc; }} locl; \
         feature ss01 {{ lookupflag UseMarkFilteringSet [grave]; sub b by c; lookupflag UseMarkFilteringSet [acute]; sub c by d; }} ss01; \
         feature mark {{ pos base b.sc <anchor 0 0> mark @TOP; }} mark;"
    );
    let Compilation { mut gsub, mut gpos, mut gdef, .. } = full(&code);
    // An extension lookup has no type of its own once it is empty.
    let lookups = &mut gsub.as_mut().unwrap().lookup_list.lookups;
    let count = lookups.len();
    let gone = SingleSubst::format_2(cover_of("a"), vec![glyph("b.sc")]);
    lookups.push(
        SubstitutionLookup::Extension(Lookup::new(LookupFlag::empty(), vec![ExtensionSubtable::Single(ExtensionSubstFormat1::new(1, gone))])).into(),
    );
    cut(kept(), &mut gsub, &mut gpos, &mut gdef).unwrap();

    let bytes = dump_table(gsub.as_ref().unwrap()).unwrap();
    let read = read_fonts::tables::gsub::Gsub::read(bytes.as_slice().into()).unwrap();
    let lookups = read.lookup_list().unwrap().lookups();
    let subtables: Vec<(u16, u16)> = lookups
        .iter()
        .map(|lookup| match lookup.unwrap() {
            read_fonts::tables::gsub::SubstitutionLookup::Single(l) => (l.lookup_type(), l.sub_table_count()),
            read_fonts::tables::gsub::SubstitutionLookup::Ligature(l) => (l.lookup_type(), l.sub_table_count()),
            other => panic!("a lookup of type {}", other.lookup_type()),
        })
        .collect();
    assert_eq!(subtables.len(), count + 1);
    assert_eq!(subtables[count], (1, 0));
    assert_eq!(subtables.iter().filter(|(_, subtables)| *subtables == 0).count(), 2, "{subtables:?}");
    let features = read.feature_list().unwrap();
    assert_eq!(features.feature_records().iter().map(|f| f.feature_tag().to_string()).collect::<Vec<_>>(), ["liga", "ss01"]);
    let scripts = read.script_list().unwrap();
    let latin = scripts.script_records()[0].script(scripts.offset_data()).unwrap();
    let turkish = &latin.lang_sys_records()[0];
    assert_eq!((turkish.lang_sys_tag(), turkish.lang_sys(latin.offset_data()).unwrap().feature_indices().len()), (Tag::new(b"TRK "), 0));

    let bytes = dump_table(gpos.as_ref().unwrap()).unwrap();
    let read = read_fonts::tables::gpos::Gpos::read(bytes.as_slice().into()).unwrap();
    let read_fonts::tables::gpos::PositionLookup::MarkToBase(marks) = read.lookup_list().unwrap().lookups().get(0).unwrap() else { panic!() };
    assert_eq!(marks.sub_table_count(), 0);
    assert_eq!(read.feature_list().unwrap().feature_records().len(), 0);

    let bytes = dump_table(gdef.as_ref().unwrap()).unwrap();
    let read = read_fonts::tables::gdef::Gdef::read(bytes.as_slice().into()).unwrap();
    let sets = read.mark_glyph_sets_def().unwrap().unwrap();
    let sizes: Vec<usize> = sets.coverages().iter().map(|set| set.unwrap().iter().count()).collect();
    assert_eq!(sizes, [0, 1]);
}

fn cover_of(name: &str) -> CoverageTable {
    std::iter::once(glyph(name)).collect()
}

#[test]
fn feature_variations_keep_their_records_and_name_the_features_left() {
    let Compilation { mut gsub, .. } =
        full("feature ss01 { sub a by b.sc; } ss01; feature ss02 { sub b by b.sc; } ss02; feature ss03 { sub c by d; } ss03;");
    let other = |feature: u16, lookups: Vec<u16>| FeatureTableSubstitutionRecord::new(feature, Feature::new(None, lookups));
    let record = |others| FeatureVariationRecord::new(Some(ConditionSet::new(vec![])), Some(FeatureTableSubstitution::new(others)));
    let table = gsub.as_mut().unwrap();
    table.feature_variations =
        FeatureVariations::new(vec![record(vec![other(0, vec![1])]), record(vec![other(1, vec![2]), other(2, vec![])])]).into();
    table.script_list.script_records[0].script.default_lang_sys.as_mut().unwrap().required_feature_index = 0;
    // `size` has no lookups before the cut either.
    let size = u16::try_from(table.feature_list.feature_records.len()).unwrap();
    table.feature_list.feature_records.push(FeatureRecord::new(Tag::new(b"size"), Feature::new(None, vec![])));
    table.script_list.script_records[0].script.default_lang_sys.as_mut().unwrap().feature_indices.push(size);
    cut(kept(), &mut gsub, &mut None, &mut None).unwrap();

    let table = gsub.unwrap();
    // `ss02` still acts where the second record holds.
    assert_eq!(table.feature_list.feature_records.iter().map(|f| f.feature_tag.to_string()).collect::<Vec<_>>(), ["ss02", "ss03", "size"]);
    let system = table.script_list.script_records[0].script.default_lang_sys.as_ref().unwrap();
    assert_eq!((system.required_feature_index, system.feature_indices.as_slice()), (0xFFFF, [0, 1, 2].as_slice()));
    let records = &table.feature_variations.as_ref().unwrap().feature_variation_records;
    let features = |record: &FeatureVariationRecord| {
        let others = &record.feature_table_substitution.as_ref().unwrap().substitutions;
        others.iter().map(|other| (other.feature_index, other.alternate_feature.lookup_list_indices.clone())).collect::<Vec<_>>()
    };
    assert_eq!(records.iter().map(features).collect::<Vec<_>>(), [vec![], vec![(0, vec![2]), (1, vec![])]]);
}

#[test]
fn the_check_refuses_every_table_that_was_not_cut() {
    for code in cases() {
        let Compilation { gsub, gpos, gdef, .. } = full(&code);
        let (gsub, gpos, gdef) = (gsub.as_ref(), gpos.as_ref(), gdef.as_ref());
        assert_eq!(check(names().len(), gsub, gpos, gdef), Ok(()), "{code}");
        assert_eq!(check(kept(), gsub, gpos, gdef).is_err(), LEFT_OUT.split(' ').any(|name| code.contains(name)), "{code}");
    }
}
