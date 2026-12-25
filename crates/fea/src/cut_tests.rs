#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]
//! A font cut from the full one shapes the text of its glyphs as the full font does, cut here or by a
//! whole compile.

use std::sync::{Arc, LazyLock};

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
use crate::{
    CompileRequest, Compiled, Diagnostic, GlyphClass, GlyphId16, GlyphOrder, LeftOutGlyph, Limits, MAX_GLYPHS, Severity, Tag, VirtualFiles, compile,
    first_pass,
};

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

/// The bytes of `GSUB`, `GPOS` and `GDEF`.
type Tables = [Option<Vec<u8>>; 3];

fn dumped(gsub: Option<&Gsub>, gpos: Option<&Gpos>, gdef: Option<&Gdef>) -> Tables {
    [gsub.map(|t| dump_table(t).unwrap()), gpos.map(|t| dump_table(t).unwrap()), gdef.map(|t| dump_table(t).unwrap())]
}

/// The font of `glyphs` glyphs, the advances of which differ.
fn font(glyphs: usize, tables: Tables) -> harfrust::Font {
    let mut font = FontBuilder::new();
    font.add_table(&Head { units_per_em: 1000, ..Head::default() }).unwrap();
    font.add_table(&Maxp::new(glyphs as u16)).unwrap();
    font.add_table(&Hhea { number_of_h_metrics: glyphs as u16, ..Hhea::default() }).unwrap();
    font.add_table(&Hmtx::new((0..glyphs).map(|id| LongMetric::new(500 + 10 * id as u16, 0)).collect(), Vec::new())).unwrap();
    font.add_table(&Cmap::from_mappings((1..glyphs).map(|id| (letter(id), GlyphId16::new(id as u16).into()))).unwrap()).unwrap();
    for (tag, table) in [b"GSUB", b"GPOS", b"GDEF"].into_iter().zip(tables) {
        if let Some(table) = table {
            font.add_raw(Tag::new(tag), table);
        }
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

/// Every string of up to `length` of the letters.
fn texts(code: &str, length: usize) -> Vec<String> {
    let words: Vec<&str> = code.split(|c: char| !(c.is_ascii_alphanumeric() || "._".contains(c))).collect();
    let mut ids: Vec<usize> = (1..kept()).collect();
    ids.sort_by_key(|&id| !words.contains(&names()[id]));
    let letters: Vec<char> = ids.into_iter().take(LETTERS).map(letter).collect();
    let mut all = vec![String::new()];
    let mut start = 0;
    for _ in 0..length {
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
    let whole = dumped(gsub.as_ref(), gpos.as_ref(), gdef.as_ref());
    compare_fonts(code, &tags, gsub.as_ref(), &whole, &dumped(small_gsub.as_ref(), small_gpos.as_ref(), small_gdef.as_ref()), 4)
}

/// The same with the tables of both fonts as bytes; `gsub` is the full one's.
fn compare_fonts(code: &str, tags: &[Tag], gsub: Option<&Gsub>, full: &Tables, cut: &Tables, length: usize) -> Compared {
    let all = names().len();
    let [_, _, gdef] = full;
    let mut compared = Compared::default();
    for language in [None, Some("tr")] {
        let small = Shaper::new(font(kept(), cut.clone()), tags, language);
        let plain = Shaper::new(font(kept(), [None, None, cut[2].clone()]), &[], language);
        let whole = Shaper::new(font(all, full.clone()), tags, language);
        let ends = gsub.iter().flat_map(|gsub| (1..=gsub.lookup_list.lookups.len()).map(|end| up_to(gsub, end)));
        let step = |gsub: Gsub| Shaper::new(font(all, [Some(dump_table(&gsub).unwrap()), None, gdef.clone()]), tags, language);
        let steps: Vec<Shaper> = ends.map(step).collect();
        for text in texts(code, length) {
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

// ── Through the whole compile ──

fn list(names: &str) -> Vec<String> {
    names.split(' ').map(String::from).collect()
}

fn left_out(names: Vec<String>) -> impl Iterator<Item = LeftOutGlyph> {
    names.into_iter().map(|name| LeftOutGlyph { name, ..LeftOutGlyph::default() })
}

/// The font with every glyph, the one without some, and that one of a source with more glyphs than glyph
/// ids can number, for which the text of the code loses its rules.
static WHOLE: LazyLock<GlyphOrder> = LazyLock::new(|| GlyphOrder::new([list(KEPT), list(LEFT_OUT)].concat()).unwrap());
static FEWER: LazyLock<GlyphOrder> = LazyLock::new(|| GlyphOrder::new(list(KEPT)).unwrap().with_left_out(left_out(list(LEFT_OUT))));
static CROWDED: LazyLock<GlyphOrder> = LazyLock::new(|| {
    let unused = (0..MAX_GLYPHS).map(|n| format!("unused{n}")).collect();
    GlyphOrder::new(list(KEPT)).unwrap().with_left_out(left_out([list(LEFT_OUT), unused].concat()))
});

fn compiled(code: &str, order: &GlyphOrder, lookup_per_rule_type: bool) -> Result<Compiled, Vec<Diagnostic>> {
    let files = VirtualFiles::new("features.fea", code).unwrap();
    compile(&CompileRequest { lookup_per_rule_type, ..CompileRequest::new(&files, order) })
}

fn assert_same(code: &str, order: &GlyphOrder, lookup_per_rule_type: bool) {
    use write_fonts_052::read::{FontData, FontRead};
    let of = |order: &GlyphOrder| compiled(code, order, lookup_per_rule_type).unwrap_or_else(|why| panic!("{code}: {why:#?}"));
    let (whole, fewer) = (of(&WHOLE), of(order));
    assert!(whole.left_out.is_empty() && !fewer.left_out.is_empty(), "{code}: {:?}", fewer.left_out);
    let tags: Vec<Tag> = whole.features.iter().map(|feature| feature.tag).collect();
    let gsub = whole.gsub.as_deref().map(|bytes| Gsub::read(FontData::new(bytes)).unwrap());
    let tables = |c: &Compiled| [c.gsub.clone(), c.gpos.clone(), c.gdef.clone()];
    let compared = compare_fonts(code, &tags, gsub.as_ref(), &tables(&whole), &tables(&fewer), 3);
    assert!(compared.different.is_none() && compared.texts > 100, "{code}: {compared:?}");
}

/// Languages and scripts that only a rule that goes gives a record of their own. Without it their text would
/// get the features of the default language, or of the default script.
const RECORDS: [&str; 9] = [
    "languagesystem latn dflt; feature liga { sub f i by c.sc; } liga; feature locl { script latn; language TRK; sub a by b.sc; } locl;",
    "languagesystem latn dflt; feature liga { sub f i by c.sc; } liga; feature locl { sub c by b.sc; script latn; language TRK exclude_dflt; \
     sub a by b.sc; } locl;",
    "languagesystem DFLT dflt; feature liga { sub f i by c.sc; } liga; feature locl { script latn; sub a by b.sc; } locl;",
    "languagesystem latn dflt; languagesystem latn TRK; feature liga { script latn; sub f i by c.sc; } liga; feature ss01 { sub a by b.sc; } ss01;",
    "languagesystem latn dflt; lookup l { sub a by b.sc; } l; feature liga { sub f i by c.sc; } liga; feature locl { script latn; language TRK; \
     lookup l; } locl;",
    "languagesystem latn dflt; feature liga { sub f i by c.sc; } liga; feature locl { script latn; lookup l { language TRK; sub a by b.sc; } l; } locl;",
    "languagesystem latn dflt; feature kern { pos a c 10; } kern; feature cpsp { script latn; language TRK; pos a b.sc 5; } cpsp;",
    "languagesystem latn dflt; feature liga { sub f i by c.sc; } liga; feature locl { script latn; language TRK; pos a 5; sub a by b.sc; pos b 7; } locl;",
    "languagesystem latn dflt; feature liga { sub f i by c.sc; } liga; feature locl { script latn; language TRK; ignore sub b.sc a'; pos a 5; } locl;",
];

/// Code in which the rules left could act in another way without those between, before or around them.
const NEIGHBORS: [&str; 26] = [
    "feature ccmp { sub f i by a; sub b' c by b.sc; sub a c by c.sc; } ccmp;",
    "feature kern { pos a 5; pos a b.sc -10; pos a 10; } kern;",
    "feature ss01 { sub a by b; lookup l { sub f i by f_i; } l; sub b by c; } ss01;",
    "feature ss01 { lookupflag UseMarkFilteringSet [acute grave]; sub a by b; lookupflag UseMarkFilteringSet [acute]; sub b by c; } ss01; \
     feature ss02 { sub f i by f_i; } ss02;",
    "feature ss01 { sub f i by f_i; sub a by b; sub b by c d; } ss01;",
    "feature ss01 { sub a by b; sub f by f_i i; sub b by NULL; } ss01;",
    "feature ss01 { lookup l { sub a by f; sub b by b.sc b; sub f i by c; } l; } ss01;",
    "feature ss01 { lookup l { lookupflag IgnoreMarks; sub f i by f_i; } l; sub a c by c.sc; } ss01;",
    "languagesystem DFLT dflt; feature ss01 { sub a by b; lookup l { script latn; lookupflag RightToLeft; lookupflag IgnoreMarks; sub f i by f_i; } l; \
     sub a c by c.sc; } ss01;",
    "lookup l { sub a by b; sub b by c c; sub f i by f_i; } l; feature ss01 { lookup l; } ss01;",
    "lookup l { sub a by b; sub b by c c; sub f i by f_i; } l; feature calt { sub a' lookup l c; } calt;",
    "feature ss01 { lookup l { sub a by b; sub b by c c; sub f i by f_i; } l; } ss01; feature ss02 { lookup l; } ss02;",
    "lookup l { sub a by b; ignore sub b.sc' c; } l; feature ss01 { lookup l; } ss01;",
    "lookup l { pos a 5; ignore pos b.sc' c; } l; feature kern { lookup l; } kern;",
    "languagesystem DFLT dflt; languagesystem latn dflt; feature ss01 { lookup l { sub a by b; script latn; sub f i by f_i; } l; } ss01; \
     feature ss02 { lookup l; } ss02;",
    "feature calt { except a b sub b by b.sc; sub b' by c; } calt;",
    "lookup l { sub b by b.sc; } l; feature calt { sub [a b]' lookup l c; sub a' c by a.sc; } calt;",
    "feature kern { pos [a b.sc] c 10; pos [a] d 5; pos b.sc d 5; } kern;",
    "feature kern { pos [a] [b.sc] 10; pos [a] [b.sc c] 5; pos b c 5; } kern;",
    "feature kern { pos [a] [b.sc] 10; subtable; pos a c 5; enum pos [a b] d 5; } kern;",
    "feature kern { pos [a b.sc] [c] 10; pos [b a] [d] 5; pos [b a] [c f] 7; pos b.sc d 1; } kern;",
    "feature aalt { feature liga; feature smcp; } aalt; lookup l { sub f i by f_i; } l; feature liga { lookup l; } liga; feature smcp { sub a by a.sc; } smcp;",
    "feature smcp { sub [a b c] by [a.sc b.sc c.sc]; sub f i by f_i; } smcp;",
    "feature ss01 { @x = [a b.sc]; sub b by b.sc; } ss01; feature ss02 { sub @x by c; } ss02;",
    "markClass acute <anchor 0 0> @TOP; markClass grave <anchor 0 0> @LOW; feature mark { pos base a <anchor 1 1> mark @TOP <anchor 2 2> mark @LOW; \
     pos base c <anchor 3 3> mark @LOW; } mark;",
    "feature ccmp { sub f i by f_i; lookupflag UseMarkFilteringSet [grave]; sub f i by a; } ccmp;",
];

/// Compiled with the glyphs and then cut, or from text without the rules: both shape as the full font does.
#[test]
fn a_font_compiled_without_glyphs_shapes_the_others_as_the_full_one() {
    for code in RECORDS.iter().chain(&NEIGHBORS) {
        assert_same(code, &FEWER, false);
        assert_same(code, &CROWDED, false);
    }
    let types = "feature liga { sub a by b; sub f i by f_i; sub b by c; } liga;";
    for order in [&*FEWER, &*CROWDED] {
        assert_same(types, order, true);
    }
}

/// Also where the full font passes through a glyph that the smaller ones lack, both ways to make them agree.
#[test]
fn rules_that_lose_their_result_stop_the_same_text_by_both_ways() {
    for code in [
        "feature calt { sub a' b by b.sc; sub a' by c; } calt;",
        "feature calt { sub [a b]' c by [a.sc b.sc]; sub [a b]' by d; } calt;",
        "feature calt { sub f' i' a by f_i; sub f' by c; sub i' by d; } calt;",
        "feature calt { sub a' b by c b.sc; sub b' c from [b.sc f_i]; sub [a b]' by d; } calt;",
        "feature calt { except a b sub b by b.sc; sub b' by c; } calt;",
        "feature calt { except c a sub [a b] by [a.sc b.sc]; sub [a b]' by d; } calt;",
        "feature rclt { rsub [a c]' b by [b.sc d]; rsub [a c]' by f; } rclt;",
        "feature rclt { rsub a' b by b.sc; rsub a' by f; } rclt;",
        "lookup l { pos a b.sc 5; } l; feature kern { pos a' lookup l b; pos a' 7; } kern;",
    ] {
        let of = |order: &GlyphOrder| compiled(code, order, false).unwrap_or_else(|why| panic!("{code}: {why:#?}"));
        let fonts = [of(&FEWER), of(&CROWDED)];
        let [cut, rewritten] = fonts.map(|c| {
            let tags: Vec<Tag> = c.features.iter().map(|feature| feature.tag).collect();
            Shaper::new(font(kept(), [c.gsub, c.gpos, c.gdef]), &tags, None)
        });
        for text in texts(code, 3) {
            assert_eq!(rewritten.shape(&text), cut.shape(&text), "{code}: {text:?}");
        }
    }
}

/// `a` becomes `b` by way of a glyph the font does not have: nothing leads to `b` then.
#[test]
fn a_step_through_a_left_out_glyph_leaves_the_first_one() {
    let code = "feature ss01 { lookup l { sub a by a.x; } l; lookup m { sub a.x by b; } m; } ss01;";
    for (order, count, want) in [(&*WHOLE, names().len(), "b"), (&*FEWER, kept(), "a")] {
        let compiled = compiled(code, order, false).unwrap();
        let shaper = Shaper::new(font(count, [compiled.gsub, None, None]), &[Tag::new(b"ss01")], None);
        assert_eq!(shaper.shape("a")[0][0], i64::from(glyph(want).to_u16()));
        assert_eq!(compiled.left_out.len(), if want == "a" { 2 } else { 0 });
    }
}

/// The compiler reads the whole code, so a rule does not take its error with it.
#[test]
fn errors_in_rules_that_go_are_errors() {
    for (code, message) in [
        ("feature liga { sub nosuch f by f_i; sub a by c; } liga;", Diagnostic::NO_GLYPH),
        ("feature smcp { sub [a b] by [b.sc]; sub f_i by nosuch; } smcp;", Diagnostic::NO_GLYPH),
        ("feature smcp { sub [a b.sc] by [a.sc b c]; } smcp;", "the replacement class has 3 glyphs and the target class 2"),
    ] {
        let found = compiled(code, &FEWER, false).unwrap_err();
        let whole = compiled(code, &WHOLE, false).unwrap_err();
        assert_eq!(found, whole, "{code}");
        assert!(found.iter().any(|d| d.message.contains(message)), "{code}: {found:#?}");
    }
}

/// Nothing that comes out of a compile names a glyph the font does not have.
#[test]
fn every_result_is_without_the_glyphs() {
    let code = "table GDEF { GlyphClassDef [a b.sc], [f_i], [acute grave], ; } GDEF; table vmtx { VertAdvanceY a 900; VertAdvanceY b.sc 800; \
                VertOriginY f_i 700; } vmtx; feature ss01 { sub a by b; sub b by b.sc; } ss01; feature ss02 { sub c by b.sc; } ss02;";
    let of = compiled(code, &FEWER, false).unwrap();
    assert_eq!(of.vmtx.advances.keys().copied().collect::<Vec<_>>(), [glyph("a")]);
    assert!(of.vmtx.origins.is_empty());
    assert_eq!(of.features.iter().map(|f| f.tag).collect::<Vec<_>>(), [Tag::new(b"ss01")]);
    assert_eq!(of.left_out.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(), ["sub b by b.sc;", "sub c by b.sc;"]);

    let files = VirtualFiles::new("features.fea", code).unwrap();
    let request = CompileRequest::new(&files, &FEWER);
    let first = first_pass(&request).unwrap();
    // The feature counts as written, so nothing is generated in its place.
    assert_eq!(first.features, [(Tag::new(b"ss01"), false), (Tag::new(b"ss02"), false)]);
    let classes: Vec<_> = first.gdef_classes.unwrap().into_iter().collect();
    assert_eq!(classes, [(glyph("a"), GlyphClass::Base), (glyph("acute"), GlyphClass::Mark)]);
    let read = |bytes: Option<Vec<u8>>| {
        use write_fonts_052::read::{FontData, FontRead};
        Gsub::read(FontData::new(&bytes.unwrap())).unwrap()
    };
    assert_eq!(check(kept(), Some(&read(first.gsub)), None, None), Ok(()));
    assert_eq!(check(kept(), Some(&read(of.gsub)), None, None), Ok(()));

    // Each lookup keeps its number, and the place it was written at.
    let debug = compile(&CompileRequest { debug_lookups: true, ..request }).unwrap().lookup_debug.unwrap();
    assert!(debug.gsub.len() == 2 && debug.gsub.iter().all(|origin| origin.place.is_some()), "{debug:?}");
    assert_eq!(debug.gsub.iter().map(|origin| origin.feature.is_some()).collect::<Vec<_>>(), [true, false]);
}

/// The list of rules is for the user: when it would take too much, the font is made without it.
#[test]
fn a_list_of_rules_that_cannot_be_made_stops_no_compile() {
    let names = |letter: char| (0..100).map(|n| format!("{letter}{n}")).collect::<Vec<_>>();
    let mut kept = [vec![".notdef".to_string()], names('x'), names('y')].concat();
    let gone = kept.pop().unwrap();
    let order = GlyphOrder::new(kept).unwrap().with_left_out(left_out(vec![gone]));
    let rules: String = (0..99).map(|n| format!("sub @x' y{n} by @y;\n")).collect();
    let code = format!("@x = [{}];\n@y = [{}];\nfeature ss01 {{\n{rules}}} ss01;", names('x').join(" "), names('y').join(" "));
    let files = VirtualFiles::new("features.fea", &code).unwrap();
    let limits = Limits { text_bytes: 10_000, ..Limits::NATIVE };
    let of = compile(&CompileRequest { limits, ..CompileRequest::new(&files, &order) }).unwrap();
    assert!(of.gsub.is_some() && of.left_out.is_empty());
    assert!(of.warnings.iter().any(|d| d.severity == Severity::Warning && d.message.contains("could not be listed")), "{:?}", of.warnings);
}

#[test]
fn names_of_left_out_glyphs_stand_for_them() {
    let with = |name: &str, production: &str, cid: u32| LeftOutGlyph { name: name.into(), production_name: Some(production.into()), cid: Some(cid) };
    let font = GlyphOrder::new(list(".notdef a b"))
        .unwrap()
        .with_production_names([("a", "uni0061"), ("b", "x")])
        .with_cids([("a", 1), ("b", 2)])
        // A glyph of the font has the first name; the last is another's production name.
        .with_left_out([with("a", "q", 7), with("c", "b", 1), with("d", "uni0061", 3), with("x", "uni0078", 4)]);
    assert_eq!((font.len(), font.id("c"), font.id("uni0061"), font.id("x")), (3, None, Some(GlyphId16::new(1)), None));
    let all = font.with_all().unwrap();
    let ids = ["a", "b", "c", "d", "x", "uni0061", "uni0078", "q"].map(|name| all.id(name).map(|id| id.to_u16()));
    assert_eq!(ids, [Some(1), Some(2), Some(3), Some(4), Some(5), Some(1), Some(5), None]);
    assert_eq!([1, 2, 3, 4, 7].map(|cid| all.cid_name(cid)), [Some("a"), Some("b"), Some("d"), Some("x"), None]);

    // The last glyph id there is, and one more.
    let font = || GlyphOrder::new((1..MAX_GLYPHS).map(|n| format!("g{n}")).collect()).unwrap();
    assert_eq!(font().with_left_out([with("c", "c1", 1)]).with_all().unwrap().len(), MAX_GLYPHS);
    assert!(font().with_left_out([with("c", "c1", 1), with("d", "d1", 2)]).with_all().is_none());
}
