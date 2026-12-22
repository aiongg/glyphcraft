//! Production names and categories as fontc's `glyphs-reader/src/glyphdata.rs` tests expect them
//! (<https://github.com/googlefonts/fontc> at 4504578, Apache-2.0); most of those cases come from
//! glyphsLib's `tests/glyphdata_test.py` (Apache-2.0). One run names every case that differs.

use crate::{Category, GlyphData, SubCategory};

/// `query_production_names` and `synthetic_production_names`; a glyph fontc gives no other name
/// keeps its own.
#[test]
fn production_names() {
    let data = GlyphData::new().unwrap();
    let cases: &[(&str, &str)] = &[
        ("A", "A"),
        ("z", "z"),
        ("nbspace", "uni00A0"),
        ("nonbreakingspace", "uni00A0"),
        ("uni00A0", "uni00A0"),
        ("guillemetleft", "guillemotleft"),
        ("twosevenths", "two_fraction_seven"),
        ("idotaccent", "i.loclTRK"),
        ("idotless", "dotlessi"),
        ("Jacute", "uni004A0301"),
        ("scurl", "u1DF1E"),
        ("Delta", "uni0394"),
        ("increment", "uni2206"),
        ("dog-ko", "uniB3C5"),
        ("bau-kannada", "uni0CAC0CCC"),
        ("EnglandFlag", "u1F3F4E0067E0062E0065E006EE0067E007F"),
        ("pileOfPoo", "u1F4A9"),
        ("lam_alef-ar.fina", "uni06440627.fina"),
        ("Ech_Vew-arm.liga", "uni0535054E.liga"),
        ("aiMatra_anusvara-deva", "uni09480902"),
        ("aiMatra_reph_anusvara-deva", "uni09480930094D0902"),
        ("ca_iMatra-tamil", "uni0B9A0BBF"),
        ("ch_ya-deva", "uni091B094D092F"),
        ("d_dh_ya-deva", "uni0926094D0927094D092F"),
        ("da-khmer.below.ro", "uni17D2178A.ro"),
        ("da_rVocalicMatra-deva", "uni09260943"),
        ("dd_dda-deva", "uni0921094D0921"),
        ("eShortMatra_reph_anusvara-deva", "uni09460930094D0902"),
        ("ech_vew-arm.liga.sc", "uni0565057E.liga.sc"),
        ("finalkaf_qamats-hb", "uni05DA05B8"),
        ("finalkaf_sheva-hb", "uni05DA05B0"),
        ("finalkafdagesh_qamats-hb", "uniFB3A05B8"),
        ("finalkafdagesh_sheva-hb", "uniFB3A05B0"),
        ("h_la-deva", "uni0939094D0932"),
        ("ha_iMatra-tamil", "uni0BB90BBF"),
        ("hatafpatah_siluqleft-hb", "uni05B205BD"),
        ("iMark_toandakhiat-khmer.narrow", "uni17B717CD.narrow"),
        ("idotaccent.sc", "i.loclTRK.sc"),
        ("iiMatra_reph-deva", "uni09400930094D"),
        ("iiMatra_reph-deva.alt2", "uni09400930094D.alt2"),
        ("j_ny-deva", "uni091C094D091E094D"),
        ("j_ny-deva.alt2", "uni091C094D091E094D.alt2"),
        ("mo-khmer.below.ro", "uni17D21798.ro"),
        ("moMa_underscore-thai", "uni0E21005F"),
        ("nno-khmer.below.narrow1", "uni17D2178E.narrow1"),
        ("nyo-khmer.full.below.narrow", "uni17D21789.full.below.narrow"),
        ("sh_ra_iiMatra-tamil", "uni0BB60BCD0BB00BC0"),
        ("A_A", "A_A"),
        ("a_a.sc", "a_a.sc"),
        ("brevecomb_acutecomb", "uni03060301"),
        ("brevecomb_acutecomb.case", "uni03060301.case"),
        ("pileOfPoo_pileOfPoo", "u1F4A9_u1F4A9"),
        ("pileOfPoo.ss01", "u1F4A9.ss01"),
        ("lam_alef-ar.fina.ss02", "uni06440627.fina.ss02"),
        ("one-han.half.vert", "uni3021.half.vert"),
        ("one_parenleft-han.vert", "uni30210028.vert"),
        ("one_one-han.paren", "uni30213021.paren"),
        ("one_parenleftsmall-han.vert", "uni3021FE59.vert"),
    ];
    let mut wrong: Vec<String> = Vec::new();
    for (name, want) in cases {
        let got = data.production_name(name, &[]);
        if got != *want {
            wrong.push(format!("{name}: {got}, expected {want}"));
        }
    }
    // The first code point a glyph lists decides (`codepoint_lookup_uses_first_listed_codepoint`).
    for (codes, want) in [([0x1D76F, 0x1D6C1], "u1D76F"), ([0x1D6C1, 0x1D76F], "u1D6C1")] {
        let got = data.production_name("Nablasansbold-math", &codes);
        if got != want {
            wrong.push(format!("Nablasansbold-math {codes:x?}: {got}, expected {want}"));
        }
    }
    assert!(wrong.is_empty(), "{} names differ:\n{}", wrong.len(), wrong.join("\n"));
}

/// `py_test_category`, `unicode_legacy_only_prod_name`, `py_category_by_unicode`, `py_bug_232`,
/// `known_name_with_unknown_mark` and `match_prod_name_with_suffix`.
#[test]
fn categories() {
    use Category::*;
    use SubCategory as S;
    type Kind = Option<(Category, Option<SubCategory>)>;
    let data = GlyphData::new().unwrap();
    let kind = |name: &str, codes: &[u32]| -> Kind {
        let info = data.lookup(name, codes);
        info.category.map(|c| (c.value, info.sub_category.map(|s| s.value)))
    };
    let cases: &[(&str, Kind)] = &[
        (".notdef", Some((Separator, None))),
        ("uni000D", Some((Separator, None))),
        ("boxHeavyUp", Some((Symbol, Some(S::Geometry)))),
        ("eacute", Some((Letter, None))),
        ("Abreveacute", Some((Letter, None))),
        ("C-fraktur", Some((Letter, None))),
        ("fi", Some((Letter, Some(S::Ligature)))),
        ("fi.alt", Some((Letter, Some(S::Ligature)))),
        ("hib-ko", Some((Letter, Some(S::Syllable)))),
        ("one.foo", Some((Number, Some(S::DecimalDigit)))),
        ("one_two.foo", Some((Number, Some(S::Ligature)))),
        ("o_f_f_i", Some((Letter, Some(S::Ligature)))),
        ("o_f_f_i.foo", Some((Letter, Some(S::Ligature)))),
        ("ain_alefMaksura-ar.fina", Some((Letter, Some(S::Ligature)))),
        ("brevecomb", Some((Mark, Some(S::Nonspacing)))),
        ("brevecomb.case", Some((Mark, Some(S::Nonspacing)))),
        ("brevecomb_acutecomb", Some((Mark, Some(S::Nonspacing)))),
        ("brevecomb_acutecomb.case", Some((Mark, Some(S::Nonspacing)))),
        ("caroncomb_dotaccentcomb", Some((Mark, Some(S::Nonspacing)))),
        ("dieresiscomb_caroncomb", Some((Mark, Some(S::Nonspacing)))),
        ("dieresiscomb_macroncomb", Some((Mark, Some(S::Nonspacing)))),
        ("dotaccentcomb_macroncomb", Some((Mark, Some(S::Nonspacing)))),
        ("macroncomb_dieresiscomb", Some((Mark, Some(S::Nonspacing)))),
        ("dotaccentcomb_o", Some((Mark, Some(S::Nonspacing)))),
        ("macronlowmod_O", Some((Mark, Some(S::Modifier)))),
        ("O_o", Some((Letter, Some(S::Ligature)))),
        ("O_dotaccentcomb_o", Some((Letter, Some(S::Ligature)))),
        ("O_dotaccentcomb", Some((Letter, None))),
        ("O_period", Some((Letter, Some(S::Ligature)))),
        ("O_nbspace", Some((Letter, None))),
        ("_a", None),
        ("_aaa", None),
        ("dal_alef-ar", Some((Letter, Some(S::Ligature)))),
        ("dal_lam-ar.dlig", Some((Letter, Some(S::Ligature)))),
        ("po-khmer", Some((Letter, None))),
        ("po-khmer.below", Some((Mark, Some(S::Nonspacing)))),
        ("po-khmer.below.ro", Some((Mark, Some(S::Nonspacing)))),
        ("uniFDFA", Some((Letter, Some(S::Ligature)))),
        ("uniFDFB", Some((Letter, Some(S::Ligature)))),
        ("uniFBF9", Some((Letter, Some(S::Ligature)))),
        ("uniE000", Some((Letter, Some(S::Compatibility)))),
        ("longlowtonecomb-nko", Some((Mark, Some(S::Nonspacing)))),
        ("uni17BF.b", Some((Letter, None))),
        ("i_acutecombcombcy", Some((Letter, None))),
    ];
    let mut wrong: Vec<String> = Vec::new();
    for (name, want) in cases {
        let got = kind(name, &[]);
        if got != *want {
            wrong.push(format!("{name}: {got:?}, expected {want:?}"));
        }
    }
    let by_code = kind("SignU.bn", &[0x09C1]);
    if by_code != Some((Mark, Some(S::Nonspacing))) {
        wrong.push(format!("SignU.bn at U+09C1: {by_code:?}"));
    }
    assert!(wrong.is_empty(), "{} categories differ:\n{}", wrong.len(), wrong.join("\n"));
}
