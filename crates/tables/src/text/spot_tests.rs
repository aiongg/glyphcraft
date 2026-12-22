//! The spot listings of `kern`, `BASE` and `GPOS=pairs` on tables built field by field. The
//! expected text is what AFDKO spot 5.0.1 printed (`spot -ngid -t TAG=LEVEL`, standard output
//! unbuffered, since spot crashes when it frees some of these tables) for fonts built with
//! fontTools around the same table bytes.
#![allow(clippy::string_slice)]

use super::*;
use crate::sfnt::Flavour;
use write_fonts::dump_table;
use write_fonts::tables::maxp::Maxp;
use write_fonts::tables::post::Post;

pub(super) const NAMES: [&str; 7] = [".notdef", "A", "V", "T", "o", "acute", "grave"];

pub(super) fn words(v: &[u16]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_be_bytes()).collect()
}

pub(super) fn font(tag: Tag, data: Vec<u8>) -> SfntFont {
    let mut f = SfntFont::new(Flavour::TrueType);
    f.insert(*b"maxp", dump_table(&Maxp::new(NAMES.len() as u16)).unwrap());
    f.insert(*b"post", dump_table(&Post::new_v2(NAMES.iter().copied())).unwrap());
    f.insert(tag, data);
    f
}

pub(super) fn show(f: &SfntFont, tag: Tag, view: &str, offset: u32) -> String {
    super::view(f, &ViewOptions { view: view.into(), tables: vec![tag], table_offsets: vec![(tag, offset)], ..Default::default() }).unwrap()
}

pub(super) fn n(v: i16) -> u16 {
    v as u16
}

/// A Microsoft `kern` table: a format 0 subtable (A V -50, T o -80) and a format 2 subtable
/// (left classes A V T as rows 1 0 2, right classes V T o as columns 1 0 2; A V -40, T o -70).
pub(super) fn ms_format0() -> Vec<u16> {
    vec![0, 26, 0x0001, 2, 12, 1, 0, 1, 2, n(-50), 3, 4, n(-80)]
}

pub(super) fn ms_format2() -> Vec<u16> {
    vec![0, 52, 0x0201, 6, 14, 24, 34, 1, 3, 40, 34, 46, 2, 3, 2, 0, 4, 0, 0, 0, 0, n(-40), 0, 0, 0, n(-70)]
}

/// An Apple `kern` table: format 0 (A V -50) and format 3 (five glyphs; values 0, -60, 25; left
/// classes A T = 1, right classes V o = 1; index [0, 0, 2, 1]).
pub(super) fn apple_format0() -> Vec<u16> {
    vec![0, 22, 0x0000, 0, 1, 6, 0, 0, 1, 2, n(-50)]
}

pub(super) fn apple_format3() -> Vec<u16> {
    vec![0, 34, 0x0003, 0, 5, 0x0302, 0x0200, 0, n(-60), 25, 0x0001, 0x0001, 0x0000, 0x0001, 0x0001, 0x0000, 0x0201]
}

pub(super) fn kern_table(microsoft: bool, subtables: &[Vec<u16>]) -> Vec<u8> {
    let n = subtables.len() as u16;
    let mut v = if microsoft { vec![0, n] } else { vec![1, 0, 0, n] };
    for s in subtables {
        v.extend(s);
    }
    words(&v)
}

#[test]
fn kern_listings_print_as_spot_does() {
    let ms = font(*b"kern", kern_table(true, &[ms_format0(), ms_format2()]));
    assert_eq!(
        show(&ms, *b"kern", "headers", 0x290),
        "### [kern] (00000290) [Microsoft format]\nversion=0\nnTables=2\n--- subtable[0]\nversion =0\nlength  =26\ncoverage=0001\n--- format 0\nnPairs       =2\nsearchRange  =12\nentrySelector=1\nrangeShift   =0\n--- subtable[1]\nversion =0\nlength  =52\ncoverage=0201\n--- format 2\nrowWidth        =6\nleftClassOffset =000e\nrightClassOffset=0018\narrayOffset     =0022\n--- left class table\nfirstGlyph=1\nnGlyphs   =3\n--- right class table\nfirstGlyph=2\nnGlyphs   =3\n--- value array[left,right]=non-zero value\n"
    );
    assert_eq!(
        show(&ms, *b"kern", "indices", 0x290),
        "### [kern] (00000290) [Microsoft format]\nversion=0\nnTables=2\n--- subtable[0]\nversion =0\nlength  =26\ncoverage=0001\n--- format 0\nnPairs       =2\nsearchRange  =12\nentrySelector=1\nrangeShift   =0\n--- pair[index]={left,right,value+}\n[0]={1,2,-50} [1]={3,4,-80} \n--- subtable[1]\nversion =0\nlength  =52\ncoverage=0201\n--- format 2\nrowWidth        =6\nleftClassOffset =000e\nrightClassOffset=0018\narrayOffset     =0022\n--- left class table\nfirstGlyph=1\nnGlyphs   =3\n--- classes[index]=class\n[0]=0028 [1]=0022 [2]=002e \n--- right class table\nfirstGlyph=2\nnGlyphs   =3\n--- classes[index]=class\n[0]=0002 [1]=0000 [2]=0004 \n--- value array[left,right]=non-zero value\n[1,1]=-40 [2,2]=-70 \n"
    );
    assert_eq!(
        show(&ms, *b"kern", "names", 0x290),
        "### [kern] (00000290) [Microsoft format]\nversion=0\nnTables=2\n--- subtable[0]\nversion =0\nlength  =26\ncoverage=0001\n--- format 0\nnPairs       =2\nsearchRange  =12\nentrySelector=1\nrangeShift   =0\n--- pair[index]={left,right,value+}\n[0]={<A>,<V>,-50} [1]={<T>,<o>,-80} \n--- subtable[1]\nversion =0\nlength  =52\ncoverage=0201\n--- format 2\nrowWidth        =6\nleftClassOffset =000e\nrightClassOffset=0018\narrayOffset     =0022\n--- left class table\nfirstGlyph=1\nnGlyphs   =3\n--- classes[index]=class\n[0]=0028 [1]=0022 [2]=002e \n--- right class table\nfirstGlyph=2\nnGlyphs   =3\n--- classes[index]=class\n[0]=0002 [1]=0000 [2]=0004 \n--- value array[left,right]=non-zero value\n[1,1]=-40 [2,2]=-70 \n"
    );
    let apple = font(*b"kern", kern_table(false, &[apple_format0(), apple_format3()]));
    assert_eq!(
        show(&apple, *b"kern", "headers", 0x290),
        "### [kern] (00000290) [Apple format]\nversion=1.0 (00010000)\nnTables=2\n--- subtable[0]\nlength    =22\ncoverage  =0000\ntupleIndex=0\n--- format 0\nnPairs       =1\nsearchRange  =6\nentrySelector=0\nrangeShift   =0\n--- subtable[1]\nlength    =34\ncoverage  =0003\ntupleIndex=0\n--- format 3\nglyphCount        =5\nkernValueCount =3\nleftClassCount=2\nrightClassCount =2\nflags=0\n"
    );
    assert_eq!(
        show(&apple, *b"kern", "indices", 0x290),
        "### [kern] (00000290) [Apple format]\nversion=1.0 (00010000)\nnTables=2\n--- subtable[0]\nlength    =22\ncoverage  =0000\ntupleIndex=0\n--- format 0\nnPairs       =1\nsearchRange  =6\nentrySelector=0\nrangeShift   =0\n--- pair[index]={left,right,value+}\n[0]={1,2,-50} \n--- subtable[1]\nlength    =34\ncoverage  =0003\ntupleIndex=0\n--- format 3\nglyphCount        =5\nkernValueCount =3\nleftClassCount=2\nrightClassCount =2\nflags=0\n--- kernValue[index]=value\n[0]=0, [1]=-60, [2]=25, \n--- leftClass[glyphIndex]=class value\n[0=0 [1=1 [2=0 [3=1 [4=0 \n--- rightClass[glyphIndex]=class value\n[0]=0 [1]=0 [2]=1 [3]=0 [4]=1 \n--- kernValueIndex[index]=kern value index\n[0]=0 [1]=0 [2]=2 [3]=1 \n"
    );
    assert_eq!(
        show(&apple, *b"kern", "names", 0x290),
        "### [kern] (00000290) [Apple format]\nversion=1.0 (00010000)\nnTables=2\n--- subtable[0]\nlength    =22\ncoverage  =0000\ntupleIndex=0\n--- format 0\nnPairs       =1\nsearchRange  =6\nentrySelector=0\nrangeShift   =0\n--- pair[index]={left,right,value+}\n[0]={<A>,<V>,-50} \n--- subtable[1]\nlength    =34\ncoverage  =0003\ntupleIndex=0\n--- format 3\nglyphCount        =5\nkernValueCount =3\nleftClassCount=2\nrightClassCount =2\nflags=0\n--- kernValue[index]=value\n[0]=0, [1]=-60, [2]=25, \n--- leftClass[glyphIndex]=class value\n[0]<.notdef>=0 [1]<A>=1 [2]<V>=0 [3]<T>=1 [4]<o>=0 \n--- rightClass[glyphIndex]=class value\n[0]<.notdef>=0 [1]<A>=0 [2]<V>=1 [3]<T>=0 [4]<o>=1 \n--- kernValueIndex[index]=kern value index\n[0]=0 [1]=0 [2]=2 [3]=1 \n"
    );
    let f2 = font(*b"kern", kern_table(true, &[ms_format2()]));
    assert_eq!(show(&f2, *b"kern", "pairs", 0), "--- format 2 [left right value]\nA V -40\nT o -70\n");
    let f3 = font(*b"kern", kern_table(false, &[apple_format3()]));
    assert_eq!(
        show(&f3, *b"kern", "pairs", 0),
        "--- format 3 [left right value]\nA .notdef 25\nA A 25\nA V -60\nA T 25\nA o -60\nT .notdef 25\nT A 25\nT V -60\nT T 25\nT o -60\n"
    );
}

/// Horizontal axis: tags ideo romn; DFLT with values -120 <0>, a default MinMax (format 1 and a
/// format 3 coordinate with a device table) and a TRK MinMax (formats 2 and 4, a kern feature
/// MinMax); latn with values -110 <0>. Vertical axis: tag ideo; DFLT with two values.
pub(super) fn base_table() -> Vec<u8> {
    words(&[
        1, 0, 8, 144, 4, 14, 2, 26980, 25967, 29295, 28014, 2, 17478, 19540, 14, 27745, 29806, 100, 12, 28, 1, 21586, 19232, 52, 1, 2, 8, 12, 1,
        65416, 1, 0, 6, 10, 0, 1, 65336, 3, 800, 6, 12, 13, 1, 16384, 14, 22, 1, 27493, 29294, 26, 30, 2, 65386, 3, 7, 4, 9, 1, 65531, 1, 40, 6, 0,
        0, 1, 2, 8, 12, 1, 65426, 1, 0, 4, 10, 1, 26980, 25967, 1, 17478, 19540, 8, 6, 0, 0, 0, 2, 8, 12, 1, 0, 1, 5,
    ])
}

#[test]
fn base_listings_print_as_spot_does() {
    let f = font(*b"BASE", base_table());
    assert_eq!(
        show(&f, *b"BASE", "list", 0x318),
        "### [BASE] (00000318)\nVersion  =1.0 (00010000)\nHorizAxis=0008\nVertAxis =0090\n--- Axis (0008) [horiz]\nBaseTagList   =0004\nBaseScriptList=000e\n--- BaseTagList (0004)\nBaseTagCount=2\n--- BaselineTag[index]=tag\n[0]=ideo [1]=romn \n--- BaseScriptList (000e)\nBaseScriptCount=2\n--- BaseScriptRecord[index]={BaseScriptTag,BaseScript}\n[0]={DFLT,000e} [1]={latn,0064} \n--- BaseScript (000e) [DFLT]\nBaseValues      =000c\nDefaultMinMax   =001c\nBaseLangSysCount=1\n--- BaseLangSysRecord[index]={BaseLangSysTag,MinMax}\n[0]={TRK ,0034} \n--- BaseValues (000c)\nDefaultIndex  =1\nBaseCoordCount=2\n--- BaseCoord[index]=offset\n[0]=0008 [1]=000c \n--- BaseCoord (0008)\nBaseCoordFormat=1\nCoordinate     =-120\n--- BaseCoord (000c)\nBaseCoordFormat=1\nCoordinate     =0\n--- MinMax (001c)\nMinCoord       =0006\nMaxCoord       =000a\nFeatMinMaxCount=0\n--- BaseCoord (0006)\nBaseCoordFormat=1\nCoordinate     =-200\n--- BaseCoord (000a)\nBaseCoordFormat=3\nCoordinate     =800\n--- DeviceTable (0006)\nStartSize  =12\nEndSize    =13\nDeltaFormat=1\n--- DeltaValue[index]=value\n[0]=4000 \n--- MinMax (0034)\nMinCoord       =000e\nMaxCoord       =0016\nFeatMinMaxCount=1\n--- FeatMinMaxRecord[index]={FeatureTableTag,MinCoord,MaxCoord}\n[0]={kern,001a,001e} \n--- BaseCoord (000e)\nBaseCoordFormat=2\nCoordinate     =-150\nReferenceGlyph =3\nBaseCoordPoint =7\n--- BaseCoord (0016)\nBaseCoordFormat=4\nIdBaseCoord     =9\n--- BaseCoord (001a)\nBaseCoordFormat=1\nCoordinate     =-5\n--- BaseCoord (001e)\nBaseCoordFormat=1\nCoordinate     =40\n--- BaseScript (0064) [latn]\nBaseValues      =0006\nDefaultMinMax   =0000\nBaseLangSysCount=0\n--- BaseValues (0006)\nDefaultIndex  =1\nBaseCoordCount=2\n--- BaseCoord[index]=offset\n[0]=0008 [1]=000c \n--- BaseCoord (0008)\nBaseCoordFormat=1\nCoordinate     =-110\n--- BaseCoord (000c)\nBaseCoordFormat=1\nCoordinate     =0\n--- Axis (0090) [vert]\nBaseTagList   =0004\nBaseScriptList=000a\n--- BaseTagList (0004)\nBaseTagCount=1\n--- BaselineTag[index]=tag\n[0]=ideo \n--- BaseScriptList (000a)\nBaseScriptCount=1\n--- BaseScriptRecord[index]={BaseScriptTag,BaseScript}\n[0]={DFLT,0008} \n--- BaseScript (0008) [DFLT]\nBaseValues      =0006\nDefaultMinMax   =0000\nBaseLangSysCount=0\n--- BaseValues (0006)\nDefaultIndex  =0\nBaseCoordCount=2\n--- BaseCoord[index]=offset\n[0]=0008 [1]=000c \n--- BaseCoord (0008)\nBaseCoordFormat=1\nCoordinate     =0\n--- BaseCoord (000c)\nBaseCoordFormat=1\nCoordinate     =5\n"
    );
    assert_eq!(
        show(&f, *b"BASE", "friendly", 0x318),
        "horizAxis.BaseTagList            ideo     romn     \nhorizAxis.BaseScriptList DFLT    -120  <     0> spot [WARNING]: BaseLangSysCount dump not supported.\n\n.                        latn    -110  <     0> \nspot [WARNING]: value of baseline differs by script\n\n\nvertAxis.BaseTagList            ideo     \nvertAxis.BaseScriptList  DFLT <     0> \nspot [WARNING]: nCoords not same as nTags\n\n\n"
    );
}

/// Six lookups: 0 pairs A V -50, A o 0, T o -20; 1 class pairs (left T = 1, right o = 1, V = 2,
/// T explicitly 0; [A V] x V -30, T x o -80, T x T placement 15); 2 single o +5; 3 an extension
/// holding the pair V A -40; 4 pairs A V with a y advance of -10; 5 pairs o o with placement 3
/// and advance -7. Features kern [0 1 2 5], kern [3], vkrn [4]; DFLT dflt kern; latn dflt kern
/// and vkrn, latn TRK the second kern.
fn gpos_table() -> Vec<u8> {
    words(&[
        1, 0, 10, 64, 108, 2, 17478, 19540, 14, 27745, 29806, 26, 4, 0, 0, 65535, 1, 0, 10, 1, 21586, 19232, 20, 0, 65535, 2, 0, 2, 0, 65535, 1, 1,
        3, 27493, 29294, 20, 27493, 29294, 32, 30315, 29294, 38, 0, 4, 0, 1, 2, 5, 0, 1, 3, 0, 1, 4, 6, 14, 60, 140, 162, 202, 234, 2, 0, 1, 8, 1,
        14, 4, 0, 2, 22, 32, 1, 2, 1, 3, 2, 2, 65486, 4, 0, 1, 4, 65516, 2, 0, 1, 8, 2, 40, 4, 1, 50, 60, 2, 3, 0, 0, 0, 0, 65506, 0, 0, 15, 65456,
        0, 0, 0, 1, 3, 1, 2, 3, 2, 1, 3, 3, 1, 1, 2, 3, 2, 0, 1, 1, 0, 1, 8, 1, 8, 4, 5, 1, 1, 4, 9, 0, 1, 8, 1, 2, 0, 8, 1, 12, 4, 0, 1, 18, 1, 1,
        2, 1, 1, 65496, 2, 0, 1, 8, 1, 12, 8, 0, 1, 18, 1, 1, 1, 1, 2, 65526, 2, 0, 1, 8, 1, 12, 5, 0, 1, 18, 1, 1, 4, 1, 4, 3, 65529,
    ])
}

#[test]
fn gpos_kerning_prints_as_spot_does() {
    let f = font(*b"GPOS", gpos_table());
    assert_eq!(
        show(&f, *b"GPOS", "pairs", 0),
        "Comment Begin Script DFLT Language dflt\nStartKernPairs 7\nKPX A V -50\nKPX A o 0\nKPX T o -20\nKPX V V -30\nKPX o GC_ALL_GLYPHS 5\nKPX o o 3\nKPX2 T T 15\nEndKernPairs\nComment End Script\nComment Begin Script latn Language TRK \nStartKernPairs 1\nKPX V A -40\nEndKernPairs\nComment End Script\nComment Begin Script latn Language dflt\nStartKernPairs 8\nKPX A V -50\nKPX A o 0\nKPX T o -20\nKPX V V -30\nKPX o GC_ALL_GLYPHS 5\nKPX o o 3\nKPX2 T T 15\nKPY A V -10\nEndKernPairs\nComment End Script\n"
    );
}

/// One class-pair subtable: a coverage range of 65,535 glyphs, one first class and 65,535 second
/// classes that name no glyph. Some 80 bytes that stand for four billion cells.
#[test]
fn gpos_kerning_refuses_a_grid_of_empty_classes() {
    let gpos = words(&[
        1, 0, 10, 30, 44, 1, 0x4446, 0x4C54, 8, 4, 0, 0, 0xFFFF, 1, 0, 1, 0x6B65, 0x726E, 8, 0, 1, 0, 1, 4, 2, 0, 1, 8, 2, 16, 0, 0, 0, 0, 1, 0xFFFF,
        2, 1, 0, 0xFFFE, 0,
    ]);
    let f = font(*b"GPOS", gpos);
    let options = ViewOptions { view: "pairs".into(), tables: vec![*b"GPOS"], ..Default::default() };
    let err = super::view(&f, &options).unwrap_err().to_string();
    assert!(err.contains("pairs"), "{err}");
}
