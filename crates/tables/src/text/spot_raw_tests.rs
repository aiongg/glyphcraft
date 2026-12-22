//! The `raw` listings of `GDEF` and `glyf` on tables built field by field. The expected text
//! follows AFDKO spot's `GDEFDump` (level 4) and `glyfDump` (level 3).

use super::spot_tests::{NAMES, show, words};
use super::*;
use crate::sfnt::Flavour;
use write_fonts::dump_table;
use write_fonts::tables::maxp::Maxp;
use write_fonts::tables::post::Post;

fn font(tables: &[(Tag, Vec<u8>)]) -> SfntFont {
    let mut f = SfntFont::new(Flavour::TrueType);
    f.insert(*b"maxp", dump_table(&Maxp::new(NAMES.len() as u16)).unwrap());
    f.insert(*b"post", dump_table(&Post::new_v2(NAMES.iter().copied())).unwrap());
    for (tag, data) in tables {
        f.insert(*tag, data.clone());
    }
    f
}

fn head(loca_format: u16) -> Vec<u8> {
    let mut d = vec![0u8; 54];
    d[18..20].copy_from_slice(&1000u16.to_be_bytes());
    d[50..52].copy_from_slice(&loca_format.to_be_bytes());
    d
}

fn n(v: i16) -> u16 {
    v as u16
}

#[test]
fn gdef_lists_the_class_definition_without_the_other_lists() {
    // Version 1.0: a class definition (format 1) for glyphs 1 and 2: A is a base, V a mark.
    let mut d = vec![0, 1, 0, 0];
    d.extend(words(&[12, 0, 0, 0]));
    d.extend(words(&[1, 1, 2, 1, 3]));
    let text = show(&font(&[(*b"GDEF", d)]), *b"GDEF", "raw", 0);
    assert_eq!(
        text,
        "### [GDEF] (00000000)\nVersion    =1.0 (00010000)\nGlyphClassDef =000c\nAttachList=0000\nLigCaretList =0000\nMarkAttachClassDef =0000\n\
         \n\t# Glyph Class Definitions\n--- Class (000c)\nClassFormat=1\nStartGlyph =1\nGlyphCount =2\n\
         --- ClassValueArray[index]=glyphId glyphName/CID classValue\n[0]=1 (A) 1  [1]=2 (V) 3  \n"
    );
}

#[test]
fn gdef_lists_attachment_points_ligature_carets_and_mark_glyph_sets() {
    // Version 1.2 header (14 bytes), then the three lists one after the other.
    let mut d = vec![0, 1, 0, 2];
    d.extend(words(&[0, 14, 32, 0, 58]));
    // AttachList at 14: glyph A has attachment points 3 and 5.
    d.extend(words(&[6, 1, 12, 1, 1, 1, 2, 3, 5]));
    // LigCaretList at 32: glyph V has a caret by position (250) and a caret by index (7).
    d.extend(words(&[6, 1, 12, 1, 1, 2, 2, 6, 10, 1, 250, 2, 7]));
    // MarkGlyphSetsDef at 58: one set, whose coverage (glyph A) is 8 bytes in.
    d.extend(words(&[1, 1, 0, 8, 1, 1, 1]));
    let text = show(&font(&[(*b"GDEF", d)]), *b"GDEF", "raw", 0);
    assert!(text.contains("Version    =1.0 (00010002)\n"), "{text}");
    assert!(text.contains("AttachList=000e\nLigCaretList =0020\nMarkAttachClassDef =0000\nMarkGlyphSetsDef =003a\n"), "{text}");
    assert!(
        text.contains(
            "\n\t# AttachList Definitions\n--- AttachList (000e)\nGlyphCount=1\n--- Coverage (0006)\nCoverageFormat=1\nGlyphCount    =1\n\
             --- GlyphArray[index]=glyphId glyphName/CID\n[0]=1 (A) \n--- AttachPoint[index]=offset\n[0]=000c \n\
             --- AttachPoint index [0] offset [000c]\nPointCount=2\nGlyph name (A)\nAttachment points= 3 5 \n\n"
        ),
        "{text}"
    );
    assert!(
        text.contains(
            "\n\t# Ligature Caret List Definitions\n--- LigCaretList (0020)\nLigGlyphCount=1\n--- Coverage (0006)\nCoverageFormat=1\n\
             GlyphCount    =1\n--- GlyphArray[index]=glyphId glyphName/CID\n[0]=2 (V) \n--- LigCaretList[index]=offset\n[0]=000c \n\
             --- LigGlyph index [0] offset (000c)\nCaretCount=2\nLigGlyph name (V)\n\
             --- CaretValue  Table index [0] offset [0006]\nCaretValueFormat   =1\nCoordinate   =250\n\
             --- CaretValue  Table index [1] offset [000a]\nCaretValueFormat   =2\nIdCaretValue   =7\n\n\n"
        ),
        "{text}"
    );
    assert!(
        text.ends_with(
            "\n\t# Mark Glyph Sets Definitions\n--- markGlyphSets (003a)\nMarkSetTableFormat=1\nMarkSetCount=1\n--- Coverage[index]=offset\n\
             [0]=0008 \n--- Coverage (0008)\nCoverageFormat=1\nGlyphCount    =1\n--- GlyphArray[index]=glyphId glyphName/CID\n[0]=1 (A) \n"
        ),
        "{text}"
    );
}

#[test]
fn gdef_refuses_a_table_that_is_cut_short() {
    let mut d = vec![0, 1, 0, 0];
    d.extend(words(&[12, 0, 0, 0]));
    // The class definition is missing, and so are the bytes of an attachment list.
    let f = font(&[(*b"GDEF", d.clone())]);
    let opts = ViewOptions { view: "raw".into(), tables: vec![*b"GDEF"], ..Default::default() };
    assert!(view(&f, &opts).is_err());
    d[6..8].copy_from_slice(&0x7000u16.to_be_bytes());
    assert!(view(&font(&[(*b"GDEF", d)]), &opts).is_err(), "an offset past the table");
}

/// A short `loca`, and a `glyf` of three glyphs: empty, a triangle (A) and a composite (V).
fn glyf_font() -> SfntFont {
    let mut glyf = words(&[1, 0, 0, 100, 200, 2, 0]);
    glyf.extend([0x01, 0x37, 0x01]);
    glyf.extend(words(&[0]));
    glyf.push(100);
    glyf.extend(words(&[n(-100), 0]));
    glyf.push(200);
    glyf.extend(words(&[n(-200)]));
    glyf.push(0); // pad to a multiple of two
    assert_eq!(glyf.len(), 28);
    glyf.extend(words(&[n(-1), 0, 0, 100, 200, 0x002b, 1, 10, n(-20), 0x2000, 0x0002, 1]));
    glyf.extend([5, 0xFD]);
    assert_eq!(glyf.len(), 54);
    let loca = words(&[0, 0, 14, 27, 27, 27, 27, 27]);
    font(&[(*b"head", head(0)), (*b"loca", loca), (*b"glyf", glyf)])
}

#[test]
fn glyf_lists_each_glyph_header_and_its_points_or_components() {
    let text = show(&glyf_font(), *b"glyf", "raw", 0);
    assert!(text.starts_with("### [glyf] (00000000)\n--- glyph[0]\nnumberOfContours=0\nxMin            =0\nyMin            =0\nxMax            =0\nyMax            =0\n--- glyph[1]\n"), "{text}");
    assert!(
        text.contains(
            "--- glyph[1]\nnumberOfContours=1\nxMin            =0\nyMin            =0\nxMax            =100\nyMax            =200\n\
             --- endPtsOfContours[index]=value\n[0]=2 \n--- flags[index]=value\n[0]=01 [1]=37 [2]=01 \n\
             --- xCoordinates[index]=value\n[0]=0 [1]=100 [2]=0 \n--- yCoordinates[index]=value\n[0]=0 [1]=200 [2]=0 \n"
        ),
        "{text}"
    );
    assert!(
        text.contains(
            "--- glyph[2]\nnumberOfContours=-1\nxMin            =0\nyMin            =0\nxMax            =100\nyMax            =200\n\
             --- component[0]\nflags     =002b\nglyphIndex=1\narg1      =10\narg2      =-20\n--- WE_HAVE_A_SCALE\nscale=0.500 (2000)\n\
             --- component[1]\nflags     =0002\nglyphIndex=1\narg1      =5\narg2      =-3\n--- glyph[3]\n"
        ),
        "{text}"
    );
}

#[test]
fn glyf_selects_glyphs_by_name_and_refuses_cut_data() {
    let f = glyf_font();
    let opts = ViewOptions { view: "raw".into(), tables: vec![*b"glyf"], glyphs: vec!["V".into()], ..Default::default() };
    let text = view(&f, &opts).unwrap();
    assert!(text.starts_with("### [glyf] (00000000)\n--- glyph[2]\n") && !text.contains("--- glyph[1]"), "{text}");
    let missing = ViewOptions { glyphs: vec!["nope".into()], ..opts.clone() };
    assert!(view(&f, &missing).is_err());

    // A glyph whose loca entry reaches past the table lists as an empty glyph; a table cut inside
    // a glyph is an error.
    let mut cut = f.clone();
    cut.insert(*b"glyf", cut.get(*b"glyf").unwrap()[..20].to_vec());
    let text = view(&cut, &ViewOptions { glyphs: vec!["A".into()], ..opts.clone() }).unwrap();
    assert!(text.contains("--- glyph[1]\nnumberOfContours=0\n"), "{text}");
    let mut short = f.clone();
    let loca = short.get(*b"loca").unwrap()[..4].to_vec();
    short.insert(*b"loca", loca);
    assert!(view(&short, &opts).is_err(), "a loca table that ends before its glyphs");
}

/// Every other glyph is the same composite of more components than a glyph may have: none of
/// them is printed, and the view stops instead of reading all of them for each glyph.
#[test]
fn glyf_stops_when_glyphs_share_one_endless_composite() {
    let mut glyf = words(&[n(-1), 0, 0, 0, 0]);
    glyf.extend([0x00u8, 0x22, 0, 1, 0, 0].repeat(65_536));
    let end = glyf.len() as u32;
    let table = |glyphs: u16| -> SfntFont {
        let loca: Vec<u8> = (0..=u32::from(glyphs)).flat_map(|i| (end * (i % 2)).to_be_bytes()).collect();
        let maxp = dump_table(&Maxp::new(glyphs)).unwrap();
        font(&[(*b"maxp", maxp), (*b"head", head(1)), (*b"loca", loca), (*b"glyf", glyf.clone())])
    };
    let opts = ViewOptions { view: "raw".into(), tables: vec![*b"glyf"], ..Default::default() };
    assert!(view(&table(2), &opts).unwrap().contains("--- glyph[0]\nnumberOfContours=0\n"));
    let shared = view(&table(140), &opts);
    assert!(matches!(shared, Err(TablesError::TooLarge { .. })), "{shared:?}");
}
