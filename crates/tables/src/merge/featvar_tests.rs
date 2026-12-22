//! Feature variations and `BASE` variation data merged (H.cli.6).

use std::collections::BTreeMap;

use read_fonts::types::F2Dot14;
use read_fonts::{FontData, FontRead};
use write_fonts::from_obj::ToOwnedTable;
use write_fonts::tables::gsub::{Gsub, SingleSubst, SingleSubstFormat1, SingleSubstFormat2, SubstitutionLookup, SubstitutionLookupList};
use write_fonts::tables::layout::{
    Condition, ConditionSet, Feature, FeatureList, FeatureRecord, FeatureTableSubstitution, FeatureTableSubstitutionRecord, FeatureVariationRecord,
    FeatureVariations, LangSys, Lookup, LookupFlag, Script, ScriptList, ScriptRecord,
};
use write_fonts::types::{GlyphId16, Tag as OtTag};

use super::layout::coverage;
use glyphcraft_compile::var::VarFlavour;

use super::var_tests::{at, one_in, two_in};
use super::*;
use crate::reorder::glyph_names;

/// One record: while `wght` (normalised) is in `range`, the feature `0` becomes the lookups `lookups`.
fn record(range: (f32, f32), lookups: &[u16]) -> FeatureVariationRecord {
    let condition = Condition::format_1_axis_range(0, F2Dot14::from_f32(range.0), F2Dot14::from_f32(range.1));
    FeatureVariationRecord::new(
        Some(ConditionSet::new(vec![condition])),
        Some(FeatureTableSubstitution::new(vec![FeatureTableSubstitutionRecord::new(0, Feature::new(None, lookups.to_vec()))])),
    )
}

/// `font` with a `GSUB` whose one `rvrn` feature (in `DFLT`) is empty, a single substitution
/// lookup for each pair of `pairs` (by glyph id) and the feature variation `records`.
fn with_rvrn(font: &SfntFont, pairs: &[(u16, u16)], records: Vec<FeatureVariationRecord>) -> SfntFont {
    let lookups = pairs
        .iter()
        .map(|(from, to)| {
            let cov = coverage(&[GlyphId16::new(*from)]);
            let delta = to.wrapping_sub(*from) as i16;
            let sub = if pairs.len().is_multiple_of(2) {
                SingleSubst::Format1(SingleSubstFormat1::new(cov, delta))
            } else {
                SingleSubst::Format2(SingleSubstFormat2::new(cov, vec![GlyphId16::new(*to)]))
            };
            SubstitutionLookup::Single(Lookup::new(LookupFlag::empty(), vec![sub]))
        })
        .collect();
    let scripts = ScriptList::new(vec![ScriptRecord::new(OtTag::new(b"DFLT"), Script::new(Some(LangSys::new(vec![0])), vec![]))]);
    let features = FeatureList::new(vec![FeatureRecord::new(OtTag::new(b"rvrn"), Feature::new(None, vec![]))]);
    let mut gsub = Gsub::new(scripts, features, SubstitutionLookupList::new(lookups));
    gsub.feature_variations = Some(FeatureVariations::new(records)).into();
    let mut out = font.clone();
    out.insert(*b"GSUB", write_fonts::dump_table(&gsub).unwrap());
    out
}

/// The single substitutions the `rvrn` features of the font's `GSUB` apply, by glyph names.
fn rvrn(font: &SfntFont) -> BTreeMap<String, String> {
    let names = glyph_names(font).unwrap();
    let gsub: Gsub = read_fonts::tables::gsub::Gsub::read(FontData::new(font.get(*b"GSUB").unwrap())).unwrap().to_owned_table();
    let mut out = BTreeMap::new();
    for feature in &gsub.feature_list.feature_records {
        if feature.feature_tag != OtTag::new(b"rvrn") {
            continue;
        }
        for i in &feature.feature.lookup_list_indices {
            let SubstitutionLookup::Single(l) = &*gsub.lookup_list.lookups[usize::from(*i)] else { panic!("not a single substitution") };
            for st in &l.subtables {
                let (glyphs, targets): (Vec<GlyphId16>, Vec<u16>) = match &**st {
                    SingleSubst::Format1(f) => {
                        let g = super::layout::coverage_glyphs(&f.coverage);
                        let t = g.iter().map(|g| g.to_u16().wrapping_add(f.delta_glyph_id as u16)).collect();
                        (g, t)
                    }
                    SingleSubst::Format2(f) => {
                        (super::layout::coverage_glyphs(&f.coverage), f.substitute_glyph_ids.iter().map(|g| g.to_u16()).collect())
                    }
                };
                for (g, t) in glyphs.iter().zip(targets) {
                    out.entry(names[usize::from(g.to_u16())].clone()).or_insert_with(|| names[usize::from(t)].clone());
                }
            }
        }
    }
    out
}

fn gid(font: &SfntFont, name: &str) -> u16 {
    glyph_names(font).unwrap().iter().position(|n| n == name).unwrap() as u16
}

#[test]
fn feature_variations_of_every_font_apply_where_their_conditions_hold() {
    let (one, two) = (one_in(VarFlavour::TrueType), two_in(VarFlavour::TrueType));
    // Font one: from 0.5 up `a` becomes `d` (first record); from 0.25 up `a` becomes `o`.
    let (a, o, d) = (gid(&one, "a"), gid(&one, "o"), gid(&one, "d"));
    let one = with_rvrn(&one, &[(a, d), (a, o)], vec![record((0.5, 1.0), &[0]), record((0.25, 1.0), &[1])]);
    // Font two: between 0.4 and 0.75 `b` becomes `c`.
    let (b, c) = (gid(&two, "b"), gid(&two, "c"));
    let two = with_rvrn(&two, &[(b, c)], vec![record((0.4, 0.75), &[0])]);

    let report = merge_with_report(&[one.clone(), two.clone()], &MergeOptions::default()).unwrap();
    let merged = report.font;
    assert!(report.warnings.iter().all(|w| !w.contains("feature variations")), "{:?}", report.warnings);
    let gsub = read_fonts::tables::gsub::Gsub::read(FontData::new(merged.get(*b"GSUB").unwrap())).unwrap();
    assert!(gsub.feature_variations().is_some_and(|r| r.unwrap().feature_variation_records().len() > 1));

    // 100 → 0, 300 → 0.25, 500 → 0.5, 600 → 0.625, 800 → 0.875.
    for wght in [100.0, 300.0, 500.0, 600.0, 700.0, 800.0, 900.0] {
        let instanced = rvrn(&at(&merged, wght));
        let separately = rvrn(&merge(&[at(&one, wght), at(&two, wght)], &MergeOptions::default()).unwrap());
        assert_eq!(instanced, separately, "substitutions at wght {wght}");
    }
    // Spot checks of the rules themselves.
    let at600 = rvrn(&at(&merged, 600.0));
    assert_eq!(at600.get("a").map(String::as_str), Some("d"), "the first matching record of a font wins");
    assert_eq!(at600.get("b").map(String::as_str), Some("c"));
    assert_eq!(rvrn(&at(&merged, 900.0)).get("b"), None, "font two's record ends at 0.75");
    assert_eq!(rvrn(&at(&merged, 300.0)).get("a").map(String::as_str), Some("o"));
}

#[test]
fn feature_variations_of_a_static_result_are_left_out_with_a_warning() {
    let one = one_in(VarFlavour::TrueType);
    let (a, d) = (gid(&one, "a"), gid(&one, "d"));
    let one = with_rvrn(&one, &[(a, d)], vec![record((0.5, 1.0), &[0])]);
    let options = MergeOptions { drop_tables: vec![*b"fvar"], ..MergeOptions::default() };
    let report = merge_with_report(&[one, two_in(VarFlavour::TrueType)], &options).unwrap();
    assert!(report.warnings.iter().any(|w| w.contains("feature variations") && w.contains("GSUB")), "{:?}", report.warnings);
    let gsub = read_fonts::tables::gsub::Gsub::read(FontData::new(report.font.get(*b"GSUB").unwrap())).unwrap();
    assert!(gsub.feature_variations().is_none());
}

/// The first font's layout alone, in a static result: it loses its variation data as merged
/// layout does.
#[test]
fn the_first_fonts_layout_in_a_static_result_has_no_variation_data() {
    let one = one_in(VarFlavour::TrueType);
    let (a, d) = (gid(&one, "a"), gid(&one, "d"));
    let one = with_rvrn(&one, &[(a, d)], vec![record((0.5, 1.0), &[0])]);
    let store = |font: &SfntFont| {
        let gdef = read_fonts::tables::gdef::Gdef::read(FontData::new(font.get(*b"GDEF").unwrap())).unwrap();
        gdef.item_var_store().is_some()
    };
    assert!(store(&one), "the kerning varies through the GDEF store");
    let fonts = [one, two_in(VarFlavour::TrueType)];
    let options = MergeOptions { drop_tables: vec![*b"fvar"], layout: Some(LayoutMode::Base), ..MergeOptions::default() };
    let report = merge_with_report(&fonts, &options).unwrap();
    assert!(!store(&report.font));
    let gsub = read_fonts::tables::gsub::Gsub::read(FontData::new(report.font.get(*b"GSUB").unwrap())).unwrap();
    assert!(gsub.feature_variations().is_none());
    assert!(report.warnings.iter().any(|w| w.contains("feature variations")), "{:?}", report.warnings);
    assert!(report.font.get(*b"GPOS").is_some());

    let variable = MergeOptions { layout: Some(LayoutMode::Base), ..MergeOptions::default() };
    assert!(store(&merge(&fonts, &variable).unwrap()), "a variable result keeps it");
}

/// `font` with a `BASE` whose script `script` has one baseline at `coordinate` that moves by
/// `delta` at the top of the weight axis.
fn with_base(font: &SfntFont, tag: &[u8; 4], coordinate: i16, delta: i16) -> SfntFont {
    use write_fonts::tables::base::{Axis, Base, BaseCoord, BaseScript, BaseScriptList, BaseScriptRecord, BaseTagList, BaseValues};
    use write_fonts::tables::layout::{DeviceOrVariationIndex, VariationIndex};
    use write_fonts::tables::variations::{ItemVariationData, ItemVariationStore, RegionAxisCoordinates, VariationRegion, VariationRegionList};

    let coord = BaseCoord::format_3(coordinate, Some(DeviceOrVariationIndex::VariationIndex(VariationIndex::new(0, 0))));
    let script_table = BaseScript::new(Some(BaseValues::new(0, vec![coord])), None, vec![]);
    let list = BaseScriptList::new(vec![BaseScriptRecord::new(OtTag::new(tag), script_table)]);
    let axis = Axis::new(Some(BaseTagList::new(vec![OtTag::new(b"romn")])), list);
    let mut base = Base::new(Some(axis), None);
    let region = VariationRegion::new(vec![RegionAxisCoordinates::new(F2Dot14::from_f32(0.0), F2Dot14::from_f32(1.0), F2Dot14::from_f32(1.0))]);
    let data = ItemVariationData::new(1, 1, vec![0], delta.to_be_bytes().to_vec());
    base.item_var_store = Some(ItemVariationStore::new(VariationRegionList::new(1, vec![region]), vec![Some(data)])).into();
    let mut out = font.clone();
    out.insert(*b"BASE", write_fonts::dump_table(&base).unwrap());
    out
}

/// The `romn` coordinate of each script of the `BASE` table.
fn base_coordinates(font: &SfntFont) -> BTreeMap<String, i16> {
    let base: write_fonts::tables::base::Base =
        read_fonts::tables::base::Base::read(FontData::new(font.get(*b"BASE").unwrap())).unwrap().to_owned_table();
    let axis = base.horiz_axis.as_ref().unwrap();
    let mut out = BTreeMap::new();
    for record in &axis.base_script_list.base_script_records {
        let values = record.base_script.base_values.as_ref().unwrap();
        let coordinate = match &*values.base_coords[0] {
            write_fonts::tables::base::BaseCoord::Format1(f) => f.coordinate,
            write_fonts::tables::base::BaseCoord::Format3(f) => f.coordinate,
            write_fonts::tables::base::BaseCoord::Format2(f) => f.coordinate,
        };
        out.insert(record.base_script_tag.to_string(), coordinate);
    }
    out
}

#[test]
fn base_variation_data_follows_each_font_into_the_merged_store() {
    let (one, two) = (one_in(VarFlavour::TrueType), two_in(VarFlavour::TrueType));
    let one = with_base(&one, b"latn", 100, 50);
    let two = with_base(&two, b"cyrl", 200, -80);
    let merged = merge(&[one.clone(), two.clone()], &MergeOptions::default()).unwrap();
    let base = read_fonts::tables::base::Base::read(FontData::new(merged.get(*b"BASE").unwrap())).unwrap();
    assert!(base.item_var_store().is_some_and(|s| s.unwrap().item_variation_data_count() == 2));
    for wght in [100.0, 500.0, 900.0] {
        let separately = base_coordinates(&merge(&[at(&one, wght), at(&two, wght)], &MergeOptions::default()).unwrap());
        assert_eq!(base_coordinates(&at(&merged, wght)), separately, "BASE at wght {wght}");
    }
    let top = base_coordinates(&at(&merged, 900.0));
    assert_eq!((top["latn"], top["cyrl"]), (150, 120));
}
