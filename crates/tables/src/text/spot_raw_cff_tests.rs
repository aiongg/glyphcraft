//! The `raw` listings of `CFF ` and `CFF2`. The `CFF ` text follows AFDKO spot's `CFF_dumpfi`
//! (level 4); `CFF2`, which spot does not read, keeps its layout.

use super::spot_tests::{font, show};
use super::*;

/// A CFF table built byte by byte: font name `Test`, Notice `Hi` (the first custom string),
/// FontBBox [-50 -200 1000 900], ItalicAngle -12, UniqueID 123 and two charstrings.
fn cff_table() -> Vec<u8> {
    let mut d = vec![1, 0, 4, 4];
    // Name INDEX (4..13).
    d.extend([0, 1, 1, 1, 5]);
    d.extend(b"Test");
    // Top DICT INDEX (13..39) holding a 21-byte DICT.
    d.extend([0, 1, 1, 1, 22]);
    d.extend([248, 27, 1]); // Notice 391
    d.extend([89, 251, 92, 250, 124, 250, 24, 5]); // FontBBox
    d.extend([127, 12, 2]); // ItalicAngle -12
    d.extend([247, 15, 13]); // UniqueID 123
    d.extend([28, 0, 48, 17]); // CharStrings at 48
    // String INDEX (39..46), Global Subr INDEX (46..48).
    d.extend([0, 1, 1, 1, 3]);
    d.extend(b"Hi");
    d.extend([0, 0]);
    // CharStrings INDEX (48..56): two endchar charstrings.
    d.extend([0, 2, 1, 1, 2, 3, 14, 14]);
    d
}

#[test]
fn cff_lists_the_font_information_as_spot_does() {
    let text = show(&font(*b"CFF ", cff_table()), *b"CFF ", "raw", 0x120);
    assert_eq!(
        text,
        "### [CFF_] (00000120)\n\
         FontName    =<Test>\n\
         version     =<>\n\
         Notice      =<Hi>\n\
         Copyright   =<>\n\
         FamilyName  =<>\n\
         FullName    =<>\n\
         FontBBox    =[-50 -200 1000 900]\n\
         unitsPerEm  =1000\n\
         isFixedPitch=0\n\
         ItalicAngle =-12.000 (fff40000)\n\
         UnderlinePosition =-100\n\
         UnderlineThickness=50\n\
         UniqueID    =123\n\
         Encoding    =0\n\
         charset     =0\n\
         nGlyphs     =2\n"
    );
}

#[test]
fn cff_of_a_compiled_font_lists_its_name_and_glyph_count() {
    let f = glyphcraft_model::Font::new("Spot Sample");
    let target = f.default_target().unwrap();
    let bytes = glyphcraft_compile::compile(&f, &target, glyphcraft_compile::Flavour::Cff, &glyphcraft_compile::Options::default()).unwrap().bytes;
    let sfnt = crate::sfnt::read(&bytes, 0).unwrap();
    let text = show(&sfnt, *b"CFF ", "raw", 0);
    assert!(text.starts_with("### [CFF_] (00000000)\nFontName    =<"), "{text}");
    assert!(!text.contains("FontName    =<>"), "{text}");
    assert!(text.contains("\nunitsPerEm  =1000\n"), "{text}");
    let glyphs = crate::ttx::num_glyphs(&sfnt).unwrap();
    assert!(text.ends_with(&format!("\nnGlyphs     ={glyphs}\n")), "{text}");
}

/// A CFF2 table built byte by byte: a variation store with one axis, two regions and one item
/// variation data using both, one font dict and one charstring.
fn cff2_table() -> Vec<u8> {
    let mut d = vec![2, 0, 5, 0, 13];
    // Top DICT (5..18): CharStrings at 62, FDArray at 70, vstore at 22.
    d.extend([28, 0, 62, 17, 28, 0, 70, 12, 36, 28, 0, 22, 24]);
    // Global Subr INDEX (18..22).
    d.extend([0, 0, 0, 0]);
    // VarStore (22..62): length 38, then the item variation store.
    d.extend([0, 38]);
    d.extend([0, 1, 0, 0, 0, 12, 0, 1, 0, 0, 0, 28]);
    d.extend([0, 1, 0, 2, 0, 0, 0x40, 0, 0x40, 0, 0xC0, 0, 0xC0, 0, 0, 0]);
    d.extend([0, 0, 0, 0, 0, 2, 0, 0, 0, 1]);
    // CharStrings INDEX (62..70), FDArray INDEX (70..77) with one empty font dict.
    d.extend([0, 0, 0, 1, 1, 1, 2, 139]);
    d.extend([0, 0, 0, 1, 1, 1, 1]);
    d
}

#[test]
fn cff2_lists_the_variation_store_font_dicts_and_glyph_count() {
    let text = show(&font(*b"CFF2", cff2_table()), *b"CFF2", "raw", 0);
    assert_eq!(
        text,
        "### [CFF2] (00000000)\n\
         version     =2.0\n\
         unitsPerEm  =1000\n\
         nAxes       =1\n\
         nRegions    =2\n\
         nVarData    =1\n\
         vsindex[0]  =0 1 \n\
         nFontDicts  =1\n\
         nGlyphs     =1\n"
    );
}

#[test]
fn cff_listings_stop_at_the_output_cap_and_refuse_cut_tables() {
    let mut out = Out::with_limit(64);
    assert!(matches!(super::spot_raw_cff::cff(&cff_table(), 0, &mut out), Err(TablesError::TooLarge { .. })));
    let mut out = Out::with_limit(64);
    assert!(matches!(super::spot_raw_cff::cff2(&cff2_table(), 0, &mut out), Err(TablesError::TooLarge { .. })));
    for cut in [0, 3, 10, 30] {
        let mut out = Out::new();
        assert!(super::spot_raw_cff::cff(cff_table().get(..cut).unwrap(), 0, &mut out).is_err(), "CFF cut at {cut}");
    }
    for cut in [0, 4, 12, 40] {
        let mut out = Out::new();
        assert!(super::spot_raw_cff::cff2(cff2_table().get(..cut).unwrap(), 0, &mut out).is_err(), "CFF2 cut at {cut}");
    }
}

/// CharStrings that cannot be read, or that hold more glyphs than a font can have, are an error
/// and not a glyph count of 0 or a count cut to 16 bits.
#[test]
fn cff_listings_refuse_charstrings_that_cannot_be_read() {
    let mut out = Out::new();
    assert!(super::spot_raw_cff::cff(cff_table().get(..50).unwrap(), 0, &mut out).is_err(), "{}", out.text);
    let mut d = cff2_table();
    d[7] = d.len() as u8;
    d.extend(70_000u32.to_be_bytes());
    d.push(1);
    d.extend([1u8; 70_001]);
    let mut out = Out::new();
    assert!(super::spot_raw_cff::cff2(&d, 0, &mut out).is_err(), "{}", out.text);
}

#[test]
fn a_dict_keeps_the_first_entry_of_a_repeated_operator() {
    let ops = super::txdump::parse_dict(&[140, 0, 141, 0, 142, 12, 7, 143, 12, 7, 144, 17]);
    let ops: Vec<(u16, Vec<f64>)> = ops.into_iter().map(|(op, v)| (op, v.into_iter().map(|o| o.0).collect())).collect();
    assert_eq!(ops, [(0, vec![1.0]), (1207, vec![3.0]), (17, vec![5.0])]);
}
