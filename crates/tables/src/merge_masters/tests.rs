#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_compile::var::VarAxis;
use glyphcraft_compile::var::stat::StatAxis;
use glyphcraft_compile::{Flavour, Options, compile};
use glyphcraft_model::{Component, Font, Path, PerAxis, Shape};
use read_fonts::{FontData, FontRead};
use write_fonts::from_obj::ToOwnedTable;
use write_fonts::tables::gdef::{CaretValue, Gdef, LigCaretList, LigGlyph};
use write_fonts::tables::gpos::{
    AnchorTable, BaseArray, BaseRecord, Gpos, MarkArray, MarkBasePosFormat1, MarkRecord, PairPos, PairSet, PairValueRecord, PositionLookup,
    PositionLookupList, ValueRecord,
};
use write_fonts::tables::gsub::{Gsub, SubstitutionLookup, SubstitutionLookupList};
use write_fonts::tables::layout::{
    Condition, CoverageFormat1, CoverageTable, Feature, FeatureList, FeatureRecord, LangSys, Lookup, LookupFlag, Script, ScriptList, ScriptRecord,
    SequenceContext, SequenceContextFormat3, SequenceLookupRecord,
};
use write_fonts::types::GlyphId16;

use super::*;
use crate::instance::InstanceOptions;
use crate::instance::full::{full_instance, full_instance_with};
use crate::instance::glyf::{Glyph, Metrics, read_glyf, read_metrics, write_glyf};
use crate::instance::static_tables::put_u16;
use crate::merge::layout::single_subst;

const WGHT: Tag = *b"wght";

/// A compiled font whose glyphs `boxes` are rectangles from 50 to `right`, `width` wide; `C` is
/// made of the component `A`, moved by `shift`.
fn font_with(boxes: &[(&str, f64, f64)], shift: Option<f64>) -> SfntFont {
    let mut f = Font::new("Merge Sans");
    for (name, right, width) in boxes {
        let mut g = f.glyph_mut(name).unwrap();
        g.layers[0].width = *width;
        g.layers[0].shapes.push(Shape::Path(Path::rect(50.0, 0.0, *right, 700.0)));
    }
    if let Some(shift) = shift {
        let mut g = f.glyph_mut("C").unwrap();
        g.layers[0].shapes.push(Shape::Component(Component::new("A", shift, 0.0)));
    }
    let made = compile(&f, &f.default_target().unwrap(), Flavour::TrueType, &Options::default()).unwrap();
    crate::read(&made.bytes, 0).unwrap()
}

fn font(boxes: &[(&str, f64, f64)]) -> SfntFont {
    font_with(boxes, None)
}

fn master(name: &str, font: SfntFont, at: f64) -> Master {
    Master { name: name.into(), font, location: PerAxis::as_read(vec![at]) }
}

fn wght() -> VarAxes {
    let axis = VarAxis {
        tag: OtTag::new(b"wght"),
        name: "Weight".into(),
        translations: Vec::new(),
        min: 400.0,
        default: 400.0,
        max: 800.0,
        hidden: false,
        avar: Vec::new(),
    };
    VarAxes { axes: vec![axis] }
}

fn plan(axes: &VarAxes) -> MergePlan<'_> {
    MergePlan { axes, cross_axis: &[], instances: &[], stat: None, rules: &[], rule_features: &[], optimize_deltas: true, exclude: &[] }
}

fn merged(masters: &[Master]) -> Merged {
    merge_masters(masters, &plan(&wght())).unwrap()
}

fn refused(masters: &[Master], plan: &MergePlan<'_>) -> String {
    merge_masters(masters, plan).unwrap_err().to_string()
}

fn gid(font: &SfntFont, name: &str) -> usize {
    crate::ttx::glyph_order(font).unwrap().iter().position(|n| n == name).unwrap()
}

fn glyphs_of(font: &SfntFont) -> Vec<Glyph> {
    let count = usize::from(u16_at(font.get(*b"maxp").unwrap(), 4).unwrap());
    let long = u16_at(font.get(*b"head").unwrap(), 50).unwrap() != 0;
    read_glyf(font.get(*b"glyf").unwrap(), font.get(*b"loca").unwrap(), long, count).unwrap()
}

fn set_glyphs(font: &mut SfntFont, glyphs: &[Glyph]) {
    let (glyf, loca, long) = write_glyf(glyphs).unwrap();
    font.insert(*b"glyf", glyf);
    font.insert(*b"loca", loca);
    put_u16(font, *b"head", 50, u16::from(long));
}

fn metrics_of(font: &SfntFont) -> Metrics {
    let count = usize::from(u16_at(font.get(*b"maxp").unwrap(), 4).unwrap());
    read_metrics(font.get(*b"hmtx").unwrap(), font.get(*b"hhea").unwrap(), count).unwrap()
}

/// Every glyph's points, or its components with their offsets.
fn points_of(font: &SfntFont) -> Vec<Vec<(u16, f64, f64)>> {
    let points = |g: &Glyph| match g {
        Glyph::Empty => Vec::new(),
        Glyph::Simple(s) => s.points.iter().map(|p| (0, p.0, p.1)).collect(),
        Glyph::Composite(c) => c.components.iter().map(|c| (c.gid, c.dx, c.dy)).collect(),
    };
    glyphs_of(font).iter().map(points).collect()
}

/// Glyph `name`'s right edge and advance in the static font at `wght`.
fn at(font: &SfntFont, name: &str, wght: f64) -> (i16, u16) {
    let made = full_instance(font, &[(WGHT, wght)]).unwrap();
    let id = gid(font, name);
    (glyphs_of(&made)[id].bbox()[2], metrics_of(&made).advances[id])
}

/// The tables fontmake writes into a sparse master, with the glyphs `keep` drawn; the others are
/// empty and have the advance 65,535.
fn sparse(mut font: SfntFont, keep: &[&str]) -> SfntFont {
    let ids: Vec<usize> = keep.iter().map(|n| gid(&font, n)).collect();
    let mut glyphs = glyphs_of(&font);
    let mut hmtx = Vec::new();
    let metrics = metrics_of(&font);
    for (i, g) in glyphs.iter_mut().enumerate() {
        let (mut advance, mut bearing) = (metrics.advances[i], metrics.bearings[i]);
        if !ids.contains(&i) {
            *g = Glyph::Empty;
            (advance, bearing) = (0xFFFF, 0);
        }
        hmtx.extend_from_slice(&advance.to_be_bytes());
        hmtx.extend_from_slice(&bearing.to_be_bytes());
    }
    set_glyphs(&mut font, &glyphs);
    font.insert(*b"hmtx", hmtx);
    for tag in font.tags() {
        if ![b"glyf", b"head", b"hmtx", b"loca", b"maxp", b"post"].contains(&&tag) {
            font.remove(tag);
        }
    }
    put_u16(&mut font, *b"post", 8, 0x8000);
    put_u16(&mut font, *b"post", 10, 0x8000);
    font
}

#[test]
fn masters_come_back_at_their_locations_and_mix_between_them() {
    let light = font_with(&[("A", 250.0, 500.0), ("B", 300.0, 600.0)], Some(10.0));
    let bold = font_with(&[("A", 351.0, 641.0), ("B", 300.0, 600.0)], Some(60.0));
    let made = merged(&[master("Bold", bold.clone(), 1.0), master("Light", light.clone(), 0.0)]);
    assert!(made.warnings.is_empty(), "{:?}", made.warnings);
    let font = made.font;
    assert_eq!(font.get(*b"glyf"), light.get(*b"glyf"), "the default master's outlines");
    for (master, wght) in [(&light, 400.0), (&bold, 800.0)] {
        let instance = full_instance(&font, &[(WGHT, wght)]).unwrap();
        assert_eq!(points_of(&instance), points_of(master), "at {wght}");
        assert_eq!(metrics_of(&instance), metrics_of(master), "at {wght}");
    }
    // A quarter of the way: 250 + 101/4 and 500 + 141/4.
    assert_eq!(at(&font, "A", 500.0), (275, 535));
    assert_eq!(at(&font, "B", 500.0), (300, 600));
    assert!(font.get(*b"HVAR").is_some() && font.get(*b"fvar").is_some());
    assert!(font.get(*b"avar").is_none() && font.get(*b"VVAR").is_none() && font.get(*b"cvar").is_none());
}

#[test]
fn a_sparse_master_shapes_only_the_glyphs_it_has() {
    let boxes = |a: f64, b: f64| font(&[("A", a, 500.0 + a), ("B", b, 500.0 + b)]);
    let middle = sparse(boxes(450.0, 999.0), &["A"]);
    assert!(middle.get(*b"hhea").is_none() && middle.get(*b"OS/2").is_none());
    let masters = [master("Light", boxes(200.0, 200.0), 0.0), master("Middle", middle, 0.5), master("Bold", boxes(500.0, 600.0), 1.0)];
    let made = merged(&masters);
    assert!(made.warnings.is_empty(), "{:?}", made.warnings);
    assert_eq!(at(&made.font, "A", 600.0), (450, 950));
    assert_eq!(at(&made.font, "A", 800.0), (500, 1000));
    assert_eq!(at(&made.font, "B", 600.0), (400, 900), "straight between Light and Bold");
    assert!(made.font.get(*b"MVAR").is_none(), "the underline of the sparse master is no source");
}

#[test]
fn an_outline_without_an_advance_moves_with_the_other_masters_advance() {
    let boxes = |a: f64, width: f64| font(&[("A", a, width)]);
    let mut middle = boxes(450.0, 700.0);
    let id = gid(&middle, "A");
    let mut metrics = metrics_of(&middle);
    metrics.advances[id] = 0xFFFF;
    let (hmtx, long) = crate::instance::glyf::write_metrics(&metrics);
    middle.insert(*b"hmtx", hmtx);
    put_u16(&mut middle, *b"hhea", 34, long);
    let made = merged(&[master("Light", boxes(200.0, 500.0), 0.0), master("Middle", middle, 0.5), master("Bold", boxes(500.0, 900.0), 1.0)]);
    assert_eq!(at(&made.font, "A", 600.0), (450, 700), "halfway from 500 to 900");
}

#[test]
fn a_glyph_empty_in_one_full_master_varies_between_the_others_with_a_warning() {
    let boxes = |a: f64| font(&[("A", a, 600.0)]);
    let masters = [master("Light", boxes(200.0), 0.0), master("Middle", font(&[]), 0.5), master("Bold", boxes(500.0), 1.0)];
    let made = merged(&masters);
    assert_eq!(at(&made.font, "A", 600.0).0, 350);
    assert!(made.warnings.iter().any(|w| w.contains("without an outline") && w.contains("`A`")), "{:?}", made.warnings);
}

#[test]
fn outlines_that_do_not_match_are_refused_by_name() {
    let axes = wght();
    let light = || master("Light", font_with(&[("A", 250.0, 500.0), ("B", 300.0, 600.0)], Some(0.0)), 0.0);
    let bold = |change: &dyn Fn(&mut Vec<Glyph>, &SfntFont)| {
        let mut font = font_with(&[("A", 350.0, 500.0), ("B", 400.0, 600.0)], Some(0.0));
        let mut glyphs = glyphs_of(&font);
        change(&mut glyphs, &font);
        set_glyphs(&mut font, &glyphs);
        master("Bold", font, 1.0)
    };
    let simple = |g: &mut Glyph, f: &dyn Fn(&mut crate::instance::glyf::Simple)| match g {
        Glyph::Simple(s) => f(s),
        other => panic!("{other:?}"),
    };
    let e = refused(
        &[
            light(),
            bold(&|g, f| {
                simple(&mut g[gid(f, "A")], &|s| {
                    s.points.push((60.0, 10.0));
                    s.flags.push(1);
                    s.end_pts[0] += 1;
                });
                simple(&mut g[gid(f, "B")], &|s| s.flags[2] = 0);
            }),
        ],
        &plan(&axes),
    );
    assert!(e.contains("`A` in master `Bold` has 5 points, not 4"), "{e}");
    assert!(e.contains("`B` in master `Bold` has another kind of point at point 2"), "{e}");
    let e = refused(
        &[
            light(),
            bold(&|g, f| {
                let b = gid(f, "B") as u16;
                let Glyph::Composite(c) = &mut g[gid(f, "C")] else { panic!("C is a composite") };
                c.components[0].gid = b;
            }),
        ],
        &plan(&axes),
    );
    assert!(e.contains("`C` in master `Bold` has the component `B`, not `A`"), "{e}");
    let e = refused(&[light(), bold(&|g, f| g[gid(f, "C")] = g[gid(f, "A")].clone())], &plan(&axes));
    assert!(e.contains("`C` in master `Bold` is drawn with contours"), "{e}");
    // D has an outline in Bold alone.
    let e = refused(&[light(), bold(&|g, f| g[gid(f, "D")] = g[gid(f, "A")].clone())], &plan(&axes));
    assert!(e.contains("`D` in master `Bold`"), "{e}");
}

/// `font` with programs: `fpgm`, `prep`, the control values `cvt` and the instructions `code` in `A`.
fn hinted(mut font: SfntFont, cvt: &[i16], code: &[u8]) -> SfntFont {
    font.insert(*b"fpgm", vec![0xB0, 1, 0x2C, 0x2D]);
    font.insert(*b"prep", vec![0xB0, 0, 0x21]);
    font.insert(*b"cvt ", cvt.iter().flat_map(|v| v.to_be_bytes()).collect());
    let id = gid(&font, "A");
    let mut glyphs = glyphs_of(&font);
    let Glyph::Simple(s) = &mut glyphs[id] else { panic!("A is simple") };
    s.instructions = code.to_vec();
    set_glyphs(&mut font, &glyphs);
    font
}

fn code_of(font: &SfntFont) -> Vec<u8> {
    match &glyphs_of(font)[gid(font, "A")] {
        Glyph::Simple(s) => s.instructions.clone(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn shared_programs_survive_and_control_values_vary() {
    let boxes = |a: f64| font(&[("A", a, 600.0)]);
    let light = hinted(boxes(200.0), &[10, 700, -5], &[0xB0, 0, 0x2F]);
    // Bold has no instructions of its own in `A`, which is no conflict.
    let bold = hinted(boxes(500.0), &[30, 700, -9], &[]);
    let made = merged(&[master("Light", light.clone(), 0.0), master("Bold", bold, 1.0)]);
    assert!(made.warnings.is_empty(), "{:?}", made.warnings);
    assert_eq!(code_of(&made.font), code_of(&light));
    for tag in [*b"fpgm", *b"prep", *b"cvt "] {
        assert_eq!(made.font.get(tag), light.get(tag));
    }
    let cvt = |wght: f64| {
        let made = full_instance(&made.font, &[(WGHT, wght)]).unwrap();
        made.get(*b"cvt ").unwrap().as_chunks::<2>().0.iter().map(|b| i16::from_be_bytes(*b)).collect::<Vec<_>>()
    };
    assert_eq!(cvt(600.0), [20, 700, -7]);
    assert_eq!(cvt(800.0), [30, 700, -9]);
}

#[test]
fn hinting_the_masters_do_not_share_is_left_out() {
    let boxes = |a: f64| font(&[("A", a, 600.0)]);
    let code = [0xB0, 0, 0x2F];
    let light = hinted(boxes(200.0), &[10, 700], &code);
    let other_prep = {
        let mut f = hinted(boxes(500.0), &[30, 700], &code);
        f.insert(*b"prep", vec![0xB0, 1, 0x21]);
        f
    };
    for (bold, why) in [
        (other_prep, "'prep'"),
        (hinted(boxes(500.0), &[30, 700], &[0xB0, 1, 0x2F]), "glyph `A`"),
        (hinted(boxes(500.0), &[30, 700, 1], &code), "control values"),
    ] {
        let made = merged(&[master("Light", light.clone(), 0.0), master("Bold", bold, 1.0)]);
        assert!(made.warnings.iter().any(|w| w.contains("hinting was left out") && w.contains(why)), "{why}: {:?}", made.warnings);
        assert!(code_of(&made.font).is_empty(), "{why}");
        for tag in [*b"fpgm", *b"prep", *b"cvt ", *b"cvar"] {
            assert!(made.font.get(tag).is_none(), "{why}: {}", tag_str(tag));
        }
        assert_eq!(at(&made.font, "A", 600.0).0, 350, "{why}: the outlines still vary");
    }
}

#[test]
fn metrics_vary_between_the_masters_that_state_them() {
    let with = |a: f64, x_height: u16, underline: i16| {
        let mut f = font(&[("A", a, 600.0)]);
        put_u16(&mut f, *b"OS/2", 86, x_height);
        put_u16(&mut f, *b"post", 8, underline as u16);
        f
    };
    // −32,768 says the middle master's underline is not meant.
    let masters =
        [master("Light", with(200.0, 500, -100), 0.0), master("Middle", with(300.0, 530, i16::MIN), 0.5), master("Bold", with(500.0, 540, -60), 1.0)];
    let made = merged(&masters).font;
    let read = |wght: f64| {
        let f = full_instance(&made, &[(WGHT, wght)]).unwrap();
        (u16_at(f.get(*b"OS/2").unwrap(), 86).unwrap(), u16_at(f.get(*b"post").unwrap(), 8).unwrap() as i16)
    };
    assert_eq!((read(400.0), read(600.0), read(800.0)), ((500, -100), (530, -80), (540, -60)));
    // The default of the axis sets the weight class.
    assert_eq!(u16_at(made.get(*b"OS/2").unwrap(), 4), Some(400));
}

fn gpos(tag: &[u8; 4]) -> Vec<u8> {
    let scripts = ScriptList::new(vec![ScriptRecord::new(OtTag::new(b"DFLT"), Script::new(Some(LangSys::new(vec![0])), vec![]))]);
    let features = FeatureList::new(vec![FeatureRecord::new(OtTag::new(tag), Feature::new(None, vec![]))]);
    write_fonts::dump_table(&Gpos::new(scripts, features, PositionLookupList::new(vec![]))).unwrap()
}

#[test]
fn layout_tables_must_agree_in_full_masters() {
    let axes = wght();
    let with = |a: f64, table: Option<Vec<u8>>| {
        let mut f = font(&[("A", a, 600.0)]);
        f.remove(*b"GPOS");
        if let Some(t) = table {
            f.insert(*b"GPOS", t);
        }
        f
    };
    let light = |t| master("Light", with(200.0, t), 0.0);
    let bold = |t| master("Bold", with(500.0, t), 1.0);
    let made = merged(&[light(Some(gpos(b"kern"))), bold(Some(gpos(b"kern")))]);
    assert_eq!(made.font.get(*b"GPOS"), Some(gpos(b"kern").as_slice()));

    for masters in
        [[light(Some(gpos(b"kern"))), bold(Some(gpos(b"mark")))], [light(Some(gpos(b"kern"))), bold(None)], [light(None), bold(Some(gpos(b"kern")))]]
    {
        let e = refused(&masters, &plan(&axes));
        assert!(e.contains("'GPOS'") && e.contains("`Bold`"), "{e}");
        let without = merge_masters(&masters, &MergePlan { exclude: &[*b"GPOS"], ..plan(&axes) }).unwrap();
        assert!(without.font.get(*b"GPOS").is_none());
        assert_eq!(at(&without.font, "A", 600.0).0, 350);
    }
    // A sparse master has no layout to disagree with.
    let middle = master("Middle", sparse(with(300.0, None), &["A"]), 0.5);
    let made = merged(&[light(Some(gpos(b"kern"))), middle, bold(Some(gpos(b"kern")))]);
    assert_eq!(at(&made.font, "A", 600.0).0, 300);
}

/// A `GSUB` whose `calt` runs lookup 1, a context that calls lookup 0 (A by B).
fn contextual_gsub(font: &SfntFont) -> Vec<u8> {
    let (a, b) = (gid(font, "A") as u16, gid(font, "B") as u16);
    let sub = SubstitutionLookup::Single(Lookup::new(LookupFlag::empty(), vec![single_subst(&[(a, b)].into())]));
    let coverage = CoverageTable::Format1(CoverageFormat1::new(vec![GlyphId16::new(a)]));
    let context = SequenceContext::Format3(SequenceContextFormat3::new(vec![coverage], vec![SequenceLookupRecord::new(0, 0)]));
    let context = SubstitutionLookup::Contextual(Lookup::new(LookupFlag::empty(), vec![context.into()]));
    let scripts = ScriptList::new(vec![ScriptRecord::new(OtTag::new(b"latn"), Script::new(Some(LangSys::new(vec![0])), vec![]))]);
    let features = FeatureList::new(vec![FeatureRecord::new(OtTag::new(b"calt"), Feature::new(None, vec![1]))]);
    write_fonts::dump_table(&Gsub::new(scripts, features, SubstitutionLookupList::new(vec![sub, context]))).unwrap()
}

fn gsub_of(font: &SfntFont) -> Gsub {
    read_fonts::tables::gsub::Gsub::read(FontData::new(font.get(GSUB).unwrap())).unwrap().to_owned_table()
}

/// The lookups of each feature, by tag, where the first feature variation record holds.
fn varied(gsub: &Gsub) -> Vec<(String, Vec<u16>)> {
    let records = &gsub.feature_variations.as_ref().unwrap().feature_variation_records;
    let subs = records[0].feature_table_substitution.as_ref().unwrap();
    subs.substitutions
        .iter()
        .map(|s| {
            let tag = gsub.feature_list.feature_records[usize::from(s.feature_index)].feature_tag;
            (tag.to_string(), s.alternate_feature.lookup_list_indices.clone())
        })
        .collect()
}

#[test]
fn rules_join_the_default_masters_substitutions() {
    let axes = wght();
    let with = |a: f64| {
        let mut f = font(&[("A", a, 600.0), ("B", a, 600.0), ("D", a, 600.0)]);
        let gsub = contextual_gsub(&f);
        f.insert(GSUB, gsub);
        // Justification that turns the context, lookup 1, off when a line shrinks: a script at 12, its language system
        // at 18, the priority at 22 and the list at 42.
        let jstf = [1, 0, 1, 0x6C61, 0x746E, 12, 0, 6, 0, 1, 4, 0, 20, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1u16];
        f.insert(*b"JSTF", jstf.iter().flat_map(|v| v.to_be_bytes()).collect());
        f
    };
    let masters = [master("Light", with(200.0), 0.0), master("Bold", with(500.0), 1.0)];
    let rule = |to: &str| RuleRecord { conditions: vec![(0, 0.5, 1.0)], substitutions: vec![vec![("A".into(), to.into())]] };
    let rules = [rule("D")];
    let build = |features: &[OtTag]| {
        let font = merge_masters(&masters, &MergePlan { rules: &rules, rule_features: features, ..plan(&axes) }).unwrap().font;
        (gsub_of(&font), font.get(*b"JSTF").unwrap()[44..].to_vec())
    };
    let called = |gsub: &Gsub, i: usize| match &*gsub.lookup_list.lookups[i] {
        SubstitutionLookup::Contextual(l) => {
            let context: &SequenceContext = &l.subtables[0];
            match context {
                SequenceContext::Format3(c) => c.seq_lookup_records[0].lookup_list_index,
                other => panic!("{other:?}"),
            }
        }
        other => panic!("{other:?}"),
    };

    // `rvrn` runs first, so its lookup moves the others up, the one the context calls too.
    let (gsub, justified) = build(&[OtTag::new(b"rvrn")]);
    assert_eq!(justified, [0, 2], "justification still turns the context off");
    let tags: Vec<String> = gsub.feature_list.feature_records.iter().map(|r| r.feature_tag.to_string()).collect();
    assert_eq!(tags, ["calt", "rvrn"]);
    assert_eq!(gsub.feature_list.feature_records[0].feature.lookup_list_indices, [2]);
    assert_eq!(called(&gsub, 2), 1);
    assert_eq!(varied(&gsub), [("rvrn".to_string(), vec![0])]);
    assert_eq!(gsub.script_list.script_records[0].script.default_lang_sys.as_ref().unwrap().feature_indices, [0, 1]);
    let record = &gsub.feature_variations.as_ref().unwrap().feature_variation_records[0];
    match &*record.condition_set.as_ref().unwrap().conditions[0] {
        Condition::Format1AxisRange(c) => {
            assert_eq!((c.axis_index, c.filter_range_min_value.to_f32(), c.filter_range_max_value.to_f32()), (0, 0.5, 1.0));
        }
        other => panic!("{other:?}"),
    }

    // Any other feature runs its lookup last, after the ones it has.
    let (gsub, justified) = build(&[OtTag::new(b"calt"), OtTag::new(b"rclt")]);
    assert_eq!(justified, [0, 1]);
    assert_eq!(gsub.feature_list.feature_records[0].feature.lookup_list_indices, [1]);
    assert_eq!(called(&gsub, 1), 0);
    assert_eq!(varied(&gsub), [("calt".to_string(), vec![1, 2]), ("rclt".to_string(), vec![2])]);

    let missing = [rule("D.heavy")];
    let e = refused(&masters, &MergePlan { rules: &missing, rule_features: &[OtTag::new(b"rvrn")], ..plan(&axes) });
    assert!(e.contains("`D.heavy`"), "{e}");
}

#[test]
fn a_font_without_gsub_gets_one_for_its_rules() {
    let axes = wght();
    let boxes = |a: f64| font(&[("A", a, 600.0), ("B", a, 600.0)]);
    let rules = [RuleRecord { conditions: vec![(0, 0.25, 1.0)], substitutions: vec![vec![("A".into(), "B".into())]] }];
    let masters = [master("Light", boxes(200.0), 0.0), master("Bold", boxes(500.0), 1.0)];
    let made = merge_masters(&masters, &MergePlan { rules: &rules, rule_features: &[OtTag::new(b"rvrn")], ..plan(&axes) }).unwrap();
    assert_eq!(varied(&gsub_of(&made.font)), [("rvrn".to_string(), vec![0])]);
    let made = merge_masters(&masters, &MergePlan { rules: &rules, rule_features: &[OtTag::new(b"rvrn")], exclude: &[GSUB], ..plan(&axes) }).unwrap();
    assert!(made.font.get(GSUB).is_none());
}

#[test]
fn axis_and_instance_names_take_free_ids() {
    let boxes = |a: f64| {
        let mut f = font(&[("A", a, 600.0)]);
        let name = layout_install::add_english_names(f.get(*b"name"), &[(256, "Alternate a".to_string())]).unwrap();
        f.insert(*b"name", name);
        f
    };
    let axes = wght();
    let instances = [VarInstance { name: "Semi".into(), translations: Vec::new(), postscript_name: None, coordinates: vec![600.0] }];
    let stat_axis = StatAxis { tag: OtTag::new(b"wght"), name: "Weight".into(), translations: Vec::new(), ordering: 0, values: Vec::new() };
    let input = StatInput { axes: vec![stat_axis], locations: Vec::new(), elided_fallback_name: None, warnings: Vec::new() };
    let masters = [master("Light", boxes(200.0), 0.0), master("Bold", boxes(500.0), 1.0)];
    let made = merge_masters(&masters, &MergePlan { instances: &instances, stat: Some(&input), ..plan(&axes) }).unwrap().font;
    let names = layout_install::english_names(&made).unwrap();
    let text = |id: u16| names.iter().find(|(i, _)| *i == id).map(|(_, t)| t.as_str());
    assert_eq!((text(256), text(257), text(258)), (Some("Alternate a"), Some("Weight"), Some("Semi")));
    let fvar = made.get(*b"fvar").unwrap();
    // The axis record is 16 bytes in, its name id 18 further; the instance follows.
    assert_eq!((u16_at(fvar, 34), u16_at(fvar, 36)), (Some(257), Some(258)));
    assert!(made.get(*b"STAT").is_some());
}

/// The translations of an axis name are written, and `STAT` shares the id `fvar` gives them.
#[test]
fn translated_axis_names_are_written_once() {
    let mut axes = wght();
    axes.axes[0].translations = vec![(0x407, "St\u{e4}rke".to_string())];
    let stat_axis = StatAxis {
        tag: OtTag::new(b"wght"),
        name: "Weight".into(),
        translations: axes.axes[0].translations.clone(),
        ordering: 0,
        values: Vec::new(),
    };
    let input = StatInput { axes: vec![stat_axis], locations: Vec::new(), elided_fallback_name: None, warnings: Vec::new() };
    let masters = [master("Light", font(&[("A", 200.0, 600.0)]), 0.0), master("Bold", font(&[("A", 500.0, 600.0)]), 1.0)];
    let made = merge_masters(&masters, &MergePlan { stat: Some(&input), ..plan(&axes) }).unwrap().font;
    let id = u16_at(made.get(*b"fvar").unwrap(), 34).unwrap();
    // The first design axis record: its tag, then its name id.
    let stat = made.get(*b"STAT").unwrap();
    let axis_at = usize::from(u16_at(stat, 10).unwrap());
    assert_eq!(u16_at(stat, axis_at + 4), Some(id));
    let name = read_fonts::tables::name::Name::read(FontData::new(made.get(*b"name").unwrap())).unwrap();
    let texts: Vec<(u16, String)> = name
        .name_record()
        .iter()
        .filter(|r| r.name_id().to_u16() == id)
        .map(|r| (r.language_id(), r.string(name.string_data()).unwrap().chars().collect()))
        .collect();
    assert_eq!(texts, [(0x407, "St\u{e4}rke".to_string()), (0x409, "Weight".to_string())]);
}

#[test]
fn masters_without_glyph_names_are_matched_by_id() {
    let axes = wght();
    let boxes = |a: f64| {
        let mut f = font(&[("A", a, 600.0)]);
        let mut post = f.get(*b"post").unwrap()[..32].to_vec();
        post[..4].copy_from_slice(&[0, 3, 0, 0]);
        f.insert(*b"post", post);
        f
    };
    let id = gid(&font(&[]), "A");
    let made = merged(&[master("Light", boxes(200.0), 0.0), master("Bold", boxes(500.0), 1.0)]);
    let bold = full_instance(&made.font, &[(WGHT, 800.0)]).unwrap();
    assert_eq!(glyphs_of(&bold)[id].bbox()[2], 500);

    // With another number of glyphs there is nothing to match them by.
    let mut short = boxes(500.0);
    let mut glyphs = glyphs_of(&short);
    glyphs.pop();
    set_glyphs(&mut short, &glyphs);
    put_u16(&mut short, *b"maxp", 4, glyphs.len() as u16);
    let e = refused(&[master("Light", boxes(200.0), 0.0), master("Bold", short, 1.0)], &plan(&axes));
    assert!(e.contains("`Bold`") && e.contains("no glyph names"), "{e}");
}

#[test]
fn a_component_flag_the_masters_do_not_share_is_cleared() {
    const USE_MY_METRICS: u16 = 0x0200;
    let with = |shift: f64, on: bool| {
        let mut f = font_with(&[("A", 200.0, 600.0)], Some(shift));
        let id = gid(&f, "C");
        let mut glyphs = glyphs_of(&f);
        let Glyph::Composite(c) = &mut glyphs[id] else { panic!("C is a composite") };
        c.components[0].flags = if on { c.components[0].flags | USE_MY_METRICS } else { c.components[0].flags & !USE_MY_METRICS };
        set_glyphs(&mut f, &glyphs);
        f
    };
    for (bold, kept) in [(true, true), (false, false)] {
        let made = merged(&[master("Light", with(0.0, true), 0.0), master("Bold", with(30.0, bold), 1.0)]).font;
        let Glyph::Composite(c) = &glyphs_of(&made)[gid(&made, "C")] else { panic!("C is a composite") };
        assert_eq!(c.components[0].flags & USE_MY_METRICS != 0, kept);
    }
}

#[test]
fn masters_that_cannot_make_a_font_are_refused() {
    let axes = wght();
    let f = || font(&[("A", 200.0, 600.0)]);
    let light = || master("Light", f(), 0.0);
    let other_units = {
        let mut f = f();
        put_u16(&mut f, *b"head", 18, 2048);
        f
    };
    let variable = merged(&[light(), master("Bold", f(), 1.0)]).font;
    let mut cff = f();
    for tag in [*b"glyf", *b"loca"] {
        cff.remove(tag);
    }
    cff.insert(*b"CFF ", vec![1, 0, 4, 1]);
    for (masters, why) in [
        (vec![light()], "at least two"),
        (vec![light(), master("Bold", f(), 1.5)], "`Bold` lies outside"),
        (vec![light(), master("Bold", f(), f64::NAN)], "`Bold` lies outside"),
        (vec![light(), master("Bold", f(), 0.0)], "same location"),
        (vec![master("Light", f(), 0.5), master("Bold", f(), 1.0)], "default location"),
        (vec![light(), master("Bold", other_units, 1.0)], "units per em"),
        (vec![light(), master("Bold", variable, 1.0)], "variable font itself"),
        (vec![light(), master("Bold", cff, 1.0)], "mixes TrueType and CFF"),
    ] {
        let e = refused(&masters, &plan(&axes));
        assert!(e.contains(why), "{why}: {e}");
    }
    let e = refused(&[light(), master("Bold", f(), 1.0)], &MergePlan { exclude: &[*b"glyf"], ..plan(&axes) });
    assert!(e.contains("'glyf'"), "{e}");
}

/// A rectangle font whose `GPOS` kerns `A` against `pairs` and hangs `acutecomb`'s stand-in `C`
/// on `B` at (`anchor`, 500), and whose `GDEF` has one caret in `B` at `caret`.
fn with_layout(pairs: &[(&str, i16)], anchor: i16, caret: i16) -> SfntFont {
    let mut f = font(&[("A", 200.0, 600.0)]);
    let id = |f: &SfntFont, name: &str| GlyphId16::new(u16::try_from(gid(f, name)).unwrap());
    let cover = |glyphs: Vec<GlyphId16>| CoverageTable::format_1(glyphs);
    let set = PairSet::new(
        pairs.iter().map(|(second, v)| PairValueRecord::new(id(&f, second), ValueRecord::new().with_x_advance(*v), ValueRecord::new())).collect(),
    );
    let pair = PairPos::format_1(cover(vec![id(&f, "A")]), vec![set]);
    let marks = MarkArray::new(vec![MarkRecord::new(0, AnchorTable::format_1(10, 20))]);
    let bases = BaseArray::new(vec![BaseRecord::new(vec![Some(AnchorTable::format_1(anchor, 500))])]);
    let mark = MarkBasePosFormat1::new(cover(vec![id(&f, "C")]), cover(vec![id(&f, "B")]), marks, bases);
    let lookups = vec![
        PositionLookup::Pair(Lookup::new(LookupFlag::empty(), vec![pair])),
        PositionLookup::MarkToBase(Lookup::new(LookupFlag::empty(), vec![mark])),
    ];
    let scripts = ScriptList::new(vec![ScriptRecord::new(OtTag::new(b"DFLT"), Script::new(Some(LangSys::new(vec![0])), vec![]))]);
    let features = FeatureList::new(vec![FeatureRecord::new(OtTag::new(b"kern"), Feature::new(None, vec![0, 1]))]);
    let gpos = Gpos::new(scripts, features, PositionLookupList::new(lookups));
    f.insert(*b"GPOS", write_fonts::dump_table(&gpos).unwrap());
    let gdef = Gdef {
        lig_caret_list: Some(LigCaretList::new(cover(vec![id(&f, "B")]), vec![LigGlyph::new(vec![CaretValue::format_1(caret)])])).into(),
        ..Default::default()
    };
    f.insert(*b"GDEF", write_fonts::dump_table(&gdef).unwrap());
    f
}

/// The kerning of `A` against each second glyph, the base anchor's x and the caret of the static
/// font at `wght`.
fn layout_at(font: &SfntFont, wght: f64) -> (Vec<(usize, i16)>, i16, i16) {
    let made = full_instance(font, &[(WGHT, wght)]).unwrap();
    let gpos: Gpos = read_fonts::tables::gpos::Gpos::read(FontData::new(made.get(*b"GPOS").unwrap())).unwrap().to_owned_table();
    let (mut kerns, mut anchor) = (Vec::new(), 0);
    for lookup in &gpos.lookup_list.lookups {
        match &**lookup {
            PositionLookup::Pair(l) => {
                for sub in &l.subtables {
                    let PairPos::Format1(t) = &**sub else { panic!("not pairs of glyphs") };
                    for r in t.pair_sets.iter().flat_map(|s| &s.pair_value_records) {
                        kerns.push((usize::from(r.second_glyph.to_u16()), r.value_record1.x_advance.unwrap_or(0)));
                    }
                }
            }
            PositionLookup::MarkToBase(l) => {
                let a = l.subtables[0].base_array.base_records[0].base_anchors[0].as_ref().unwrap();
                anchor = match a {
                    AnchorTable::Format1(a) => a.x_coordinate,
                    AnchorTable::Format2(a) => a.x_coordinate,
                    AnchorTable::Format3(a) => a.x_coordinate,
                };
            }
            _ => panic!("another lookup"),
        }
    }
    let gdef: Gdef = read_fonts::tables::gdef::Gdef::read(FontData::new(made.get(*b"GDEF").unwrap())).unwrap().to_owned_table();
    let caret = match &*gdef.lig_caret_list.as_ref().unwrap().lig_glyphs[0].caret_values[0] {
        CaretValue::Format1(c) => c.coordinate,
        CaretValue::Format3(c) => c.coordinate,
        CaretValue::Format2(_) => panic!("a point caret"),
    };
    (kerns, anchor, caret)
}

#[test]
fn positioning_and_carets_that_differ_vary() {
    // The pair of `A` and `C` is kerned in the bold master only.
    let light = master("Light", with_layout(&[("B", -50)], 100, 250), 0.0);
    let bold = master("Bold", with_layout(&[("B", -90), ("C", -40)], 300, 350), 1.0);
    let (b, c) = (gid(&light.font, "B"), gid(&light.font, "C"));
    let made = merged(&[light.clone(), bold.clone()]).font;
    assert_eq!(layout_at(&made, 400.0), (vec![(b, -50), (c, 0)], 100, 250));
    assert_eq!(layout_at(&made, 600.0), (vec![(b, -70), (c, -20)], 200, 300));
    assert_eq!(layout_at(&made, 800.0), (vec![(b, -90), (c, -40)], 300, 350));

    // The values that vary need the store in GDEF.
    let e = refused(&[light.clone(), bold.clone()], &MergePlan { exclude: &[*b"GDEF"], ..plan(&wght()) });
    assert!(e.contains("'GDEF'"), "{e}");
    let without = merge_masters(&[light, bold], &MergePlan { exclude: &[*b"GPOS", *b"GDEF"], ..plan(&wght()) }).unwrap().font;
    assert!(without.get(*b"GPOS").is_none() && without.get(*b"GDEF").is_none());
}

#[test]
fn carets_that_differ_in_number_are_refused() {
    let light = master("Light", with_layout(&[("B", -50)], 100, 250), 0.0);
    let mut other = with_layout(&[("B", -50)], 100, 250);
    let b = GlyphId16::new(u16::try_from(gid(&other, "B")).unwrap());
    let mut gdef = Gdef::default();
    let two = LigGlyph::new(vec![CaretValue::format_1(200), CaretValue::format_1(400)]);
    gdef.lig_caret_list = Some(LigCaretList::new(CoverageTable::format_1(vec![b]), vec![two])).into();
    other.insert(*b"GDEF", write_fonts::dump_table(&gdef).unwrap());
    let e = refused(&[light, master("Bold", other, 1.0)], &plan(&wght()));
    assert!(e.contains("'GDEF'") && e.contains("`B`") && e.contains("`Bold`"), "{e}");
}

/// Class kerning of `A`: against `B`, `value` (class 1), and nothing against the rest, in cells of
/// one format; the mark anchor is at `anchor`.
fn with_classes(value: ValueRecord, rest: ValueRecord, anchor: i16) -> SfntFont {
    use write_fonts::tables::gpos::{Class1Record, Class2Record};
    use write_fonts::tables::layout::ClassDef;
    let mut f = with_layout(&[("B", -50)], anchor, 250);
    let id = |name: &str| GlyphId16::new(u16::try_from(gid(&f, name)).unwrap());
    let cell = |v: ValueRecord| Class2Record::new(v, ValueRecord::new());
    let second: ClassDef = [(id("B"), 1u16)].into_iter().collect();
    let pair = PairPos::format_2(
        CoverageTable::format_1(vec![id("A")]),
        std::iter::empty::<(GlyphId16, u16)>().collect(),
        second,
        vec![Class1Record::new(vec![cell(rest), cell(value)])],
    );
    let mut gpos: Gpos = read_fonts::tables::gpos::Gpos::read(FontData::new(f.get(*b"GPOS").unwrap())).unwrap().to_owned_table();
    *gpos.lookup_list.lookups[0] = PositionLookup::Pair(Lookup::new(LookupFlag::empty(), vec![pair]));
    f.insert(*b"GPOS", write_fonts::dump_table(&gpos).unwrap());
    f
}

/// Right-to-left kerning moves the glyph too, and a compiler leaves out a field that is 0 in a whole subtable.
#[test]
fn a_kerning_field_only_one_master_has_varies_from_zero() {
    let zero = ValueRecord::new;
    let light = with_classes(zero().with_x_advance(-10), zero().with_x_advance(0), 100);
    let bold = with_classes(zero().with_x_placement(5).with_x_advance(-20), zero().with_x_placement(0).with_x_advance(0), 100);
    let made = merged(&[master("Light", light, 0.0), master("Bold", bold, 1.0)]).font;
    let at = |wght: f64| {
        let made = full_instance(&made, &[(WGHT, wght)]).unwrap();
        let gpos: Gpos = read_fonts::tables::gpos::Gpos::read(FontData::new(made.get(*b"GPOS").unwrap())).unwrap().to_owned_table();
        let PositionLookup::Pair(l) = &*gpos.lookup_list.lookups[0] else { panic!("not kerning") };
        let PairPos::Format2(t) = &*l.subtables[0] else { panic!("not classes") };
        let cells: Vec<(i16, i16)> = t
            .class1_records
            .iter()
            .flat_map(|r| &r.class2_records)
            .map(|c| (c.value_record1.x_placement.unwrap_or(0), c.value_record1.x_advance.unwrap_or(0)))
            .collect();
        cells.into_iter().find(|c| *c != (0, 0)).unwrap()
    };
    let axis = wght();
    let (low, high) = (axis.axes[0].min, axis.axes[0].max);
    assert_eq!((at(low), at(high)), ((0, -10), (5, -20)));
}

/// A pair subtable that moves nothing has records of no bytes, which a reader gives back as none.
#[test]
fn class_kerning_of_nothing_is_merged() {
    let empty = |anchor: i16| with_classes(ValueRecord::new(), ValueRecord::new(), anchor);
    let made = merged(&[master("Light", empty(100), 0.0), master("Bold", empty(140), 1.0)]).font;
    assert!(made.get(*b"GPOS").is_some());
}

/// The advice names the table that cannot be merged, not the first one that differs.
#[test]
fn a_gdef_conflict_beside_differing_kerning_names_gdef() {
    let light = master("Light", with_layout(&[("B", -50)], 100, 250), 0.0);
    let mut other = with_layout(&[("B", -90)], 100, 250);
    let b = GlyphId16::new(u16::try_from(gid(&other, "B")).unwrap());
    let two = LigGlyph::new(vec![CaretValue::format_1(200), CaretValue::format_1(400)]);
    let gdef = Gdef { lig_caret_list: Some(LigCaretList::new(CoverageTable::format_1(vec![b]), vec![two])).into(), ..Default::default() };
    other.insert(*b"GDEF", write_fonts::dump_table(&gdef).unwrap());
    let e = refused(&[light, master("Bold", other, 1.0)], &plan(&wght()));
    assert!(e.contains("leaving 'GDEF' out"), "{e}");
}

/// A compiled CFF font whose glyphs `boxes` are rectangles from 50 to `right`, `width` wide.
fn cff_font(boxes: &[(&str, f64, f64)]) -> SfntFont {
    let mut f = Font::new("Merge Sans");
    for (name, right, width) in boxes {
        let mut g = f.glyph_mut(name).unwrap();
        g.layers[0].width = *width;
        g.layers[0].shapes.push(Shape::Path(Path::rect(50.0, 0.0, *right, 700.0)));
    }
    let made = compile(&f, &f.default_target().unwrap(), Flavour::Cff, &Options::default()).unwrap();
    crate::read(&made.bytes, 0).unwrap()
}

/// The operations of the glyph `id` in the `CFF ` table of `font`, and its advance.
fn cff_glyph(font: &SfntFont, id: usize) -> (Vec<glyphcraft_decompile::type1::PsOp>, u16) {
    let ps = glyphcraft_decompile::bare_cff::read_cff(font.get(*b"CFF ").unwrap(), &mut Vec::new()).unwrap();
    (ps.glyphs[id].ops.clone(), metrics_of(font).advances[id])
}

#[test]
fn cff_masters_become_a_cff2_font() {
    let light = cff_font(&[("A", 250.0, 500.0)]);
    let bold = cff_font(&[("A", 351.0, 641.0)]);
    let made = merged(&[master("Light", light.clone(), 0.0), master("Bold", bold.clone(), 1.0)]).font;
    assert!(made.get(*b"CFF2").is_some() && made.get(*b"CFF ").is_none());
    assert!(made.get(*b"gvar").is_none() && made.get(*b"HVAR").is_some());
    let a = gid(&light, "A");
    let at = |wght: f64| {
        let options = InstanceOptions { downgrade_cff2: true, ..InstanceOptions::default() };
        let instance = full_instance_with(&made, &[(WGHT, wght)], &options).unwrap();
        cff_glyph(&instance, a)
    };
    // The names CFF2 does not store are in `post`.
    assert_eq!(gid(&made, "A"), a);
    for (master, wght) in [(&light, 400.0), (&bold, 800.0)] {
        assert_eq!(at(wght), cff_glyph(master, a), "at {wght}");
    }
    assert_eq!(at(500.0).1, 535, "a quarter of the way between the advances");
    assert_ne!(at(500.0).0, at(400.0).0);

    let mut two = cff_font(&[("A", 351.0, 641.0), ("B", 300.0, 600.0)]);
    let e = refused(&[master("Light", light.clone(), 0.0), master("Bold", two.clone(), 1.0)], &plan(&wght()));
    assert!(e.contains("`B`"), "an outline the default master does not have: {e}");
    two.remove(*b"CFF ");
    let e = refused(&[master("Light", light, 0.0), master("Bold", two, 1.0)], &plan(&wght()));
    assert!(e.contains("'CFF '"), "{e}");
}
