//! One hand-built table per decoder: field values, offsets within the table, and cut data.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use super::*;
use crate::sfnt::Flavour;

/// Big-endian bytes, appended field by field.
#[derive(Default)]
struct B(Vec<u8>);

impl B {
    fn u8(mut self, values: &[u8]) -> Self {
        self.0.extend_from_slice(values);
        self
    }
    fn u16(mut self, values: &[u16]) -> Self {
        for v in values {
            self.0.extend_from_slice(&v.to_be_bytes());
        }
        self
    }
    fn i16(mut self, values: &[i16]) -> Self {
        for v in values {
            self.0.extend_from_slice(&v.to_be_bytes());
        }
        self
    }
    fn u32(mut self, values: &[u32]) -> Self {
        for v in values {
            self.0.extend_from_slice(&v.to_be_bytes());
        }
        self
    }
}

/// A font of three glyphs holding `tag` and the tables it is read with.
fn font_with(tag: Tag, data: Vec<u8>) -> SfntFont {
    let mut font = SfntFont::new(Flavour::TrueType);
    font.insert(*b"maxp", B::default().u32(&[0x0000_5000]).u16(&[3]).0);
    // `vmtx` reads numOfLongVerMetrics from `vhea`, `cvar` the number of axes from `fvar`.
    let mut vhea = vec![0; 36];
    vhea[35] = 2;
    font.insert(*b"vhea", vhea);
    font.insert(*b"fvar", B::default().u16(&[1, 0, 16, 2, 1]).0);
    font.insert(tag, data);
    font
}

fn shown(tag: &[u8; 4], data: &[u8]) -> Vec<ShownTable> {
    let options = ShowOptions { tables: vec![*tag], depth: None, glyph_names: false };
    show(&font_with(*tag, data.to_vec()), &options).unwrap()
}

/// The first `error` node's text, anywhere in the tree.
fn first_error(node: &ShowNode) -> Option<String> {
    if node.kind == "error" {
        return Some(node.value.clone().unwrap_or_default());
    }
    node.children.iter().find_map(first_error)
}

/// The table is decoded without an error node and each path holds the value at the offset.
fn check(tag: &[u8; 4], data: &[u8], expected: &[(&str, &str, usize)]) {
    let tables = shown(tag, data);
    assert!(tables[0].decoded && !tables[0].truncated, "{tables:?}");
    assert_eq!(first_error(&tables[0].root), None);
    for (path, value, offset) in expected {
        let node = find(&tables, path).unwrap_or_else(|e| panic!("{path}: {e}"));
        assert_eq!((node.value.as_deref(), node.offset), (Some(*value), Some(*offset)), "{path}");
    }
}

/// Every shorter table is read without a panic, and these lengths show an `error` node.
fn check_cuts(tag: &[u8; 4], data: &[u8], lengths: &[usize]) {
    for length in 0..data.len() {
        shown(tag, &data[..length]);
    }
    for &length in lengths {
        let tables = shown(tag, &data[..length]);
        assert!(first_error(&tables[0].root).is_some() || tables[0].error.is_some(), "cut to {length}: {tables:?}");
    }
}

fn fixture(tag: &[u8; 4], data: &[u8], expected: &[(&str, &str, usize)]) {
    check(tag, data, expected);
    check_cuts(tag, data, &[0, 1, 3, data.len() - 1]);
}

/// An item variation store of one axis, one region and one delta, -7: 32 bytes.
fn store() -> Vec<u8> {
    B::default()
        .u16(&[1])
        .u32(&[12])
        .u16(&[1])
        .u32(&[22])
        // VariationRegionList
        .u16(&[1, 1, 0, 0x4000, 0x4000])
        // ItemVariationData
        .u16(&[1, 1, 1, 0])
        .i16(&[-7])
        .0
}

#[test]
fn vertical_metrics_tables() {
    let vhea = B::default().u32(&[0x0001_1000]).i16(&[500, -500, 0, 1000, 1, 2, 3, 1, 0, 0, 0, 0, 0, 0, 0]).u16(&[2]).0;
    fixture(b"vhea", &vhea, &[("vhea.version", "1.1", 0), ("vhea.vertTypoDescender", "-500", 6), ("vhea.numOfLongVerMetrics", "2", 34)]);
    let vmtx = B::default().u16(&[1000]).i16(&[20]).u16(&[900]).i16(&[-5, 7]).0;
    fixture(b"vmtx", &vmtx, &[("vmtx.vMetrics[1]", "advanceHeight 900, tsb -5", 4), ("vmtx.topSideBearings[2]", "7", 8)]);
    let vorg = B::default().u16(&[1, 0, 880, 1, 2, 900]).0;
    fixture(b"VORG", &vorg, &[("VORG.defaultVertOriginY", "880", 4), ("VORG.vertOriginYMetrics[0].vertOriginY", "900", 10)]);
}

#[test]
fn device_metrics_tables() {
    let hdmx = B::default().u16(&[0, 1]).u32(&[5]).u8(&[12, 7, 5, 6, 7]).0;
    fixture(b"hdmx", &hdmx, &[("hdmx.records[0].pixelSize", "12", 8), ("hdmx.records[0].widths", "5, 6, 7", 10)]);
    let ltsh = B::default().u16(&[0, 3]).u8(&[1, 50, 9]).0;
    fixture(b"LTSH", &ltsh, &[("LTSH.yPels", "1, 50, 9", 4)]);
    let vdmx = B::default().u16(&[1, 1, 1]).u8(&[1, 2, 1, 1]).u16(&[12, 1]).u8(&[8, 9]).u16(&[8]).i16(&[7, -2]).0;
    fixture(b"VDMX", &vdmx, &[("VDMX.ratRange[0].xRatio", "2", 7), ("VDMX.groups[0].entry[0].yMin", "-2", 20)]);
}

#[test]
fn kern_and_meta() {
    let kern = B::default().u16(&[0, 1, 0, 20, 1, 1, 6, 0, 0, 1, 2]).i16(&[-40]).0;
    fixture(b"kern", &kern, &[("kern.subtables[0].nPairs", "1", 10), ("kern.subtables[0].kernPairs[0]", "1 2 -40", 18)]);
    let meta = B::default().u32(&[1, 0, 0, 1]).u8(b"dlng").u32(&[28, 4]).u8(b"Latn").0;
    fixture(b"meta", &meta, &[("meta.dataMaps[0].tag", "dlng", 16), ("meta.dataMaps[0].data", "Latn", 28)]);
}

#[test]
fn control_values_and_programs() {
    let cvt = B::default().i16(&[10, -20]).0;
    check(b"cvt ", &cvt, &[("cvt.values[1]", "-20", 2)]);
    check_cuts(b"cvt ", &cvt, &[1, 3]);
    // PUSHB 5, FDEF, ENDF.
    for tag in [b"fpgm", b"prep"] {
        let program = [0xB0, 0x05, 0x2C, 0x2D];
        let tables = shown(tag, &program);
        let name = std::str::from_utf8(tag).unwrap();
        let push = find(&tables, &format!("{name}.instructions[0]")).unwrap();
        assert_eq!((push.value.as_deref(), push.offset), (Some("PUSHB[ ] 5"), Some(0)));
        let fdef = find(&tables, &format!("{name}.instructions[1]")).unwrap();
        assert!(fdef.value.as_deref().unwrap().starts_with("FDEF"));
        assert_eq!(fdef.offset, Some(2));
        check_cuts(tag, &program, &[1]);
    }
}

#[test]
fn palettes_and_colour_layers() {
    let cpal = B::default().u16(&[0, 2, 1, 2]).u32(&[14]).u16(&[0]).u8(&[1, 2, 3, 255, 16, 32, 48, 128]).0;
    fixture(b"CPAL", &cpal, &[("CPAL.palettes[0][0]", "#030201FF", 14), ("CPAL.palettes[0][1]", "#30201080", 18)]);
    let colr = B::default().u16(&[0, 1]).u32(&[14, 20]).u16(&[1, 1, 0, 1, 2, 3]).0;
    fixture(b"COLR", &colr, &[("COLR.baseGlyphRecords[0].glyphID", "1", 14), ("COLR.layerRecords[0].paletteIndex", "3", 22)]);
}

/// A version 1 header with the two paint lists at these offsets.
fn colr1(base_glyph_list: u32, layer_list: u32) -> B {
    B::default().u16(&[1, 0]).u32(&[0, 0]).u16(&[0]).u32(&[base_glyph_list, layer_list, 0, 0, 0])
}

#[test]
fn colour_paint_graphs_and_their_depth_limit() {
    // BaseGlyphList, then PaintGlyph over PaintSolid.
    let colr = colr1(34, 0).u32(&[1]).u16(&[1]).u32(&[10]).u8(&[10, 0, 0, 6]).u16(&[2]).u8(&[2]).u16(&[4, 0x2000]).0;
    let paint = "COLR.baseGlyphList.baseGlyphPaintRecords[0].paint";
    fixture(b"COLR", &colr, &[(&format!("{paint}.glyphID"), "2", 48), (&format!("{paint}.paint.alpha"), "0.5", 53)]);
    // A layer whose PaintColrLayers names itself.
    let cycle = colr1(0, 34).u32(&[1, 8]).u8(&[1, 1]).u32(&[0]).0;
    let tables = shown(b"COLR", &cycle);
    assert!(first_error(&tables[0].root).unwrap().contains("32"), "the graph is cut off: {tables:?}");
}

#[test]
fn svg_and_bitmap_glyphs() {
    let svg = B::default().u16(&[0]).u32(&[10, 0]).u16(&[1, 1, 2]).u32(&[14, 6]).u8(b"<svg/>").0;
    fixture(
        b"SVG ",
        &svg,
        &[("SVG.svgDocumentList.documentRecords[0].endGlyphID", "2", 14), ("SVG.svgDocumentList.documentRecords[0].document", "<svg/>", 24)],
    );
    let sbix = B::default().u16(&[1, 1]).u32(&[1, 12]).u16(&[20, 72]).u32(&[20, 20, 31, 31]).i16(&[2, -3]).u8(b"png ").u8(&[1, 2, 3]).0;
    fixture(b"sbix", &sbix, &[("sbix.strikes[0].ppem", "20", 12), ("sbix.strikes[0].glyphData[1].originOffsetY", "-3", 34)]);
    let location = B::default()
        .u16(&[3, 0])
        .u32(&[1])
        // BitmapSize
        .u32(&[56, 100, 1, 0])
        .u8(&[0; 24])
        .u16(&[1, 2])
        .u8(&[16, 17, 32, 1])
        // IndexSubTableArray and a format 1 subtable
        .u16(&[1, 2])
        .u32(&[8])
        .u16(&[1, 17])
        .u32(&[4, 0, 10, 20])
        .0;
    for tag in [b"CBLC", b"EBLC"] {
        let name = std::str::from_utf8(tag).unwrap();
        let size = format!("{name}.bitmapSizes[0]");
        fixture(
            tag,
            &location,
            &[(&format!("{size}.ppemY"), "17", 53), (&format!("{size}.indexSubTables[0].subtable.sbitOffsets"), "0, 10, 20", 72)],
        );
    }
}

#[test]
fn avar_2_with_its_index_map_and_store() {
    let avar = B::default()
        .u16(&[2, 0, 0, 1, 3])
        .i16(&[-0x4000, -0x4000, 0, 0, 0x4000, 0x4000])
        .u32(&[30, 35])
        .u8(&[0, 0])
        .u16(&[1])
        .u8(&[1])
        .u8(&store())
        .0;
    fixture(
        b"avar",
        &avar,
        &[
            ("avar.axisSegmentMaps[0]", "-1 → -1, 0 → 0, 1 → 1", 8),
            ("avar.axisIdxMap.mapData[0]", "outer 0, inner 1", 34),
            ("avar.varStore.variationRegionList.variationRegions[0][0].peakCoord", "1", 53),
            ("avar.varStore.itemVariationData[0].deltaSets[0]", "-7", 65),
        ],
    );
}

#[test]
fn metric_variations_and_gdef_share_the_store() {
    let hvar = B::default().u16(&[1, 0]).u32(&[20, 0, 0, 0]).u8(&store()).0;
    fixture(b"HVAR", &hvar, &[("HVAR.itemVariationStore.itemVariationData[0].deltaSets[0]", "-7", 50)]);
    let vvar = B::default().u16(&[1, 0]).u32(&[24, 0, 0, 0, 0]).u8(&store()).0;
    fixture(b"VVAR", &vvar, &[("VVAR.itemVariationStore.itemVariationData[0].deltaSets[0]", "-7", 54)]);
    let mvar = B::default().u16(&[1, 0, 0, 8, 1, 20]).u8(b"xhgt").u16(&[0, 0]).u8(&store()).0;
    fixture(
        b"MVAR",
        &mvar,
        &[("MVAR.valueRecords[0].valueTag", "xhgt", 12), ("MVAR.itemVariationStore.itemVariationData[0].deltaSets[0]", "-7", 50)],
    );
    let gdef = B::default().u16(&[1, 3, 0, 0, 0, 0, 0]).u32(&[18]).u8(&store()).0;
    fixture(b"GDEF", &gdef, &[("GDEF.itemVarStore.itemVariationData[0].deltaSets[0]", "-7", 48)]);
}

#[test]
fn stat_gvar_and_cvar() {
    let stat =
        B::default().u16(&[1, 1, 8, 1]).u32(&[20]).u16(&[1]).u32(&[28]).u16(&[2]).u8(b"wght").u16(&[256, 0, 2, 1, 0, 2, 257]).u32(&[400 << 16]).0;
    fixture(b"STAT", &stat, &[("STAT.designAxes[0].axisTag", "wght", 20), ("STAT.axisValues[0].value", "400", 38)]);
    let gvar =
        B::default().u16(&[1, 0, 1, 1]).u32(&[26]).u16(&[2, 0]).u32(&[28]).u16(&[0, 0, 6, 0x4000]).u16(&[1, 8, 4, 0]).u8(&[0x01, 10, 0xFD, 0x81]).0;
    let tuple = "gvar.glyphVariationData[1].tupleVariations[0]";
    fixture(b"gvar", &gvar, &[(&format!("{tuple}.xDeltas"), "10, -3", 36), (&format!("{tuple}.yDeltas"), "0, 0", 36)]);
    let cvar = B::default().u16(&[1, 0, 1, 14, 3, 0x8000, 0x4000]).u8(&[0x01, 5, 6]).0;
    fixture(b"cvar", &cvar, &[("cvar.tupleVariations[0].peakTuple", "1", 12), ("cvar.tupleVariations[0].deltas", "5, 6", 14)]);
}

#[test]
fn baseline_and_justification() {
    let base = B::default().u16(&[1, 0, 8, 0, 4, 10, 1]).u8(b"romn").u16(&[1]).u8(b"latn").u16(&[8, 6, 0, 0, 0, 1, 6, 1]).i16(&[-120]).0;
    let coord = "BASE.horizAxis.baseScriptList.baseScriptRecords[0].baseScript.baseValues.baseCoords[0].coordinate";
    fixture(b"BASE", &base, &[(coord, "-120", 40)]);
    let jstf = B::default().u16(&[1, 0, 1]).u8(b"latn").u16(&[12, 6, 10, 0, 1, 2, 1, 4]).u16(&[20, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 3]).0;
    let script = "JSTF.jstfScriptRecords[0].jstfScript";
    fixture(
        b"JSTF",
        &jstf,
        &[
            (&format!("{script}.extenderGlyph.extenderGlyphs"), "2", 20),
            (&format!("{script}.defJstfLangSys.jstfPriorities[0].shrinkageEnableGSUB.lookupListIndices"), "3", 48),
        ],
    );
}

#[test]
fn math_constants_and_variants() {
    let mut constants = B::default().u16(&[1, 0, 10, 0, 0]).u16(&[70, 55, 1000, 1300]);
    for value in 0..51u16 {
        constants = constants.u16(&[value, 0]);
    }
    let constants = constants.u16(&[60]).0;
    fixture(b"MATH", &constants, &[("MATH.mathConstants.axisHeight", "1", 22), ("MATH.mathConstants.radicalDegreeBottomRaisePercent", "60", 222)]);
    let variants = B::default().u16(&[1, 0, 0, 0, 10]).u16(&[20, 12, 0, 1, 0, 18]).u16(&[1, 1, 1]).u16(&[0, 1, 2, 800]).0;
    let record = "MATH.mathVariants.vertGlyphConstruction[0].mathGlyphVariantRecord[0]";
    fixture(b"MATH", &variants, &[(&format!("{record}.advanceMeasurement"), "800", 34)]);
}

/// A name-keyed CFF with the glyphs .notdef, A and B.
fn cff_table() -> Vec<u8> {
    B::default()
        .u8(&[1, 0, 4, 1])
        // Name INDEX
        .u16(&[1])
        .u8(&[1, 1, 2, b'T'])
        // Top DICT INDEX: version (SID 391), charset 43, CharStrings 48, Private 4 at 58
        .u16(&[1])
        .u8(&[1, 1, 19, 248, 27, 0, 28, 0, 43, 15, 28, 0, 48, 17, 28, 0, 4, 28, 0, 58, 18])
        // String INDEX, empty Global Subr INDEX
        .u16(&[1])
        .u8(&[1, 1, 4, b'1', b'.', b'0'])
        .u16(&[0])
        // charset, CharStrings, Private DICT
        .u8(&[0, 0, 34, 0, 35])
        .u16(&[3])
        .u8(&[1, 1, 2, 3, 4, 14, 14, 14])
        .u8(&[28, 1, 244, 20])
        .0
}

#[test]
fn cff_dicts_charset_and_glyph_names() {
    let cff = cff_table();
    fixture(
        b"CFF ",
        &cff,
        &[
            ("CFF.topDict.version", "1.0", 15),
            ("CFF.topDict.charset", "43", 18),
            ("CFF.topDict.Private", "4, 58", 26),
            ("CFF.charset[1]", "A", 44),
            ("CFF.charStrings[1]", "1 bytes", 56),
            ("CFF.privateDict.defaultWidthX", "500", 58),
        ],
    );
    // With no `post`, the charset names the glyphs.
    let options = ShowOptions { tables: vec![*b"CFF "], depth: None, glyph_names: true };
    let tables = show(&font_with(*b"CFF ", cff), &options).unwrap();
    let strings = find(&tables, "CFF.charStrings").unwrap();
    assert_eq!(strings.children.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), [".notdef (0)", "A (1)", "B (2)"]);
}

#[test]
fn cff2_font_dicts_and_private_dicts() {
    let cff2 = B::default()
        .u8(&[2, 0, 5])
        .u16(&[9])
        // Top DICT: CharStrings 18, FDArray 26
        .u8(&[28, 0, 18, 17, 28, 0, 26, 12, 36])
        .u32(&[0, 1])
        .u8(&[1, 1, 2, 14])
        // FDArray: one Font DICT with a Private DICT of 3 bytes at 40
        .u32(&[1])
        .u8(&[1, 1, 8, 28, 0, 3, 28, 0, 40, 18])
        .u8(&[247, 0, 10])
        .0;
    fixture(b"CFF2", &cff2, &[("CFF2.topDict.CharStrings", "18", 5), ("CFF2.fdArray[0].privateDict.StdHW", "108", 40)]);
}

/// A `GSUB` with no scripts or features and one lookup of `kind` holding `subtable`.
fn gsub_with(kind: u16, subtable: &[u8]) -> Vec<u8> {
    let mut t = B::default().u16(&[1, 0, 10, 12, 14, 0, 0, 1, 4, kind, 0, 1, 8]).0;
    t.extend_from_slice(subtable);
    t
}

#[test]
fn a_single_substitution_over_repeated_ranges_stops_at_the_limit() {
    // Format 1, delta 1, over 65,535 coverage ranges of 65,536 glyphs each.
    let mut st = B::default().u16(&[1, 6, 1, 2, 0xFFFF]);
    for _ in 0..0xFFFF {
        st = st.u16(&[0, 0xFFFF, 0]);
    }
    let tables = shown(b"GSUB", &gsub_with(1, &st.0));
    assert!(tables[0].decoded && tables[0].truncated);
    let first = find(&tables, "GSUB.lookupList.lookups[0].subtables[0].mapping").unwrap();
    assert_eq!((first.children[0].name.as_str(), first.children[0].value.as_deref()), ("0", Some("1")));
}

#[test]
fn a_long_ligature_shows_a_bounded_component_list() {
    // One ligature of 2,000 components: coverage of glyph 1, one set, one ligature (glyph 2).
    let mut st = B::default().u16(&[1, 8, 1, 14, 1, 1, 1, 1, 4, 2, 2_000]).0;
    st.extend(B::default().u16(&vec![1; 1_999]).0);
    let tables = shown(b"GSUB", &gsub_with(4, &st));
    let ligature = find(&tables, "GSUB.lookupList.lookups[0].subtables[0].ligatureSets.1[0]").unwrap();
    let text = ligature.value.clone().unwrap();
    assert!(text.ends_with(" … → 2"), "{text}");
    assert_eq!(text.split(' ').filter(|p| *p == "1").count(), MAX_LIST_ITEMS + 1);
}

#[test]
fn one_broken_private_dict_named_by_every_font_dict_stops_at_the_limit() {
    // 2,000 Font DICTs naming 200,000 bytes of operands that no operator follows.
    const FONTS: u16 = 2_000;
    let (size, private) = (200_000_u32, 26_023_u32);
    let mut cff2 = B::default().u8(&[2, 0, 5]).u16(&[7]).u8(&[29]).u32(&[16]).u8(&[12, 36]).u32(&[0]).u32(&[u32::from(FONTS)]).u8(&[2]);
    for i in 0..=FONTS {
        cff2 = cff2.u16(&[1 + 11 * i]);
    }
    for _ in 0..FONTS {
        cff2 = cff2.u8(&[29]).u32(&[size]).u8(&[29]).u32(&[private]).u8(&[18]);
    }
    assert_eq!(cff2.0.len(), private as usize);
    let mut data = cff2.0;
    data.resize(data.len() + size as usize, 139);
    assert!(shown(b"CFF2", &data)[0].truncated);
}

/// The 16-bit length of a subtable with 10,921 pairs is 4: the next one lies after the pairs.
#[test]
fn a_kern_subtable_after_one_with_a_wrapped_length_is_found() {
    let mut kern = B::default().u16(&[0, 2, 0, 4, 1, 10_921, 0, 0, 0]).0;
    let at = kern.len() + 10_921 * 6 + 6;
    kern.resize(at - 6, 0);
    kern.extend(B::default().u16(&[0, 20, 1, 1, 6, 0, 0, 1, 2]).i16(&[5]).0);
    check(b"kern", &kern, &[("kern.subtables[1].nPairs", "1", at)]);
}
