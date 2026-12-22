//! TTX text and tables made to cost far more than their size, or to be read wrongly without a word: each is refused, or
//! read in time and memory that follow its size.
#![allow(clippy::indexing_slicing, clippy::string_slice)]

use std::time::{Duration, Instant};

use super::{DumpOptions, ImportOptions, dump, dump_within, glyph_order, import, parse};
use crate::TablesError;
use crate::sfnt::{Flavour, SfntFont, Tag};

fn read(text: &str) -> Result<SfntFont, TablesError> {
    import(SfntFont::new(Flavour::TrueType), text, &ImportOptions::default())
}

fn table(text: &str, tag: &[u8; 4]) -> Vec<u8> {
    read(text).unwrap().get(*tag).unwrap().to_vec()
}

fn too_large(result: Result<impl Sized, TablesError>) {
    match result {
        Err(TablesError::TooLarge { .. }) => {}
        Err(other) => panic!("another error: {other}"),
        Ok(_) => panic!("not refused"),
    }
}

/// `<ttFont>` with a glyph order of `.notdef`, `A` and `B`, then `body`.
fn document(body: &str) -> String {
    let order = "<GlyphOrder><GlyphID name=\".notdef\"/><GlyphID name=\"A\"/><GlyphID name=\"B\"/></GlyphOrder>";
    format!("<ttFont>{order}{body}</ttFont>")
}

fn words(values: &[u16]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_be_bytes()).collect()
}

/// `maxp` for `glyphs` glyphs, without which nothing names them.
fn maxp(glyphs: u16) -> Vec<u8> {
    words(&[0, 0x5000, glyphs])
}

/// The dump of one table on its own, within a budget of 1 MB of text.
fn dump_small(tag: Tag, data: Vec<u8>, others: &[(&[u8; 4], Vec<u8>)]) -> Result<String, TablesError> {
    dump_of(tag, data, others, 1 << 20)
}

fn dump_of(tag: Tag, data: Vec<u8>, others: &[(&[u8; 4], Vec<u8>)], budget: usize) -> Result<String, TablesError> {
    let mut font = SfntFont::new(Flavour::TrueType);
    font.insert(tag, data);
    for (tag, data) in others {
        font.insert(**tag, data.clone());
    }
    dump_within(&font, &DumpOptions { tables: vec![tag], strict: true, ..DumpOptions::default() }, budget)
}

fn assert_quick(start: Instant) {
    assert!(start.elapsed() < Duration::from_secs(10), "{:?}", start.elapsed());
}

// ── Reading ────────────────────────────────────────────────────────────────────────────────────

#[test]
fn an_element_with_countless_attributes_is_refused() {
    let attributes: String = (0..200_000).map(|i| format!(" a{i}=\"\"")).collect();
    let start = Instant::now();
    too_large(parse(&format!("<a{attributes}/>")));
    assert_quick(start);
}

#[test]
fn only_the_last_element_of_a_table_is_compiled() {
    let gasp = |ppem: &str| format!("<gasp><gaspRange rangeMaxPPEM=\"{ppem}\" rangeGaspBehavior=\"3\"/></gasp>");
    let text = document(&format!("{}{}{}", gasp("not a number"), gasp("8"), gasp("9")));
    assert_eq!(table(&text, b"gasp"), words(&[0, 1, 9, 3]));
}

#[test]
fn a_control_value_far_past_the_others_is_refused() {
    let text = |index: usize| document(&format!("<cvt><cv index=\"0\" value=\"-2\"/><cv index=\"{index}\" value=\"7\"/></cvt>"));
    assert_eq!(table(&text(2), b"cvt "), [0xFF, 0xFE, 0, 0, 0, 7]);
    too_large(read(&text(100_000_000)));
}

#[test]
fn device_metrics_take_the_last_column_of_a_repeated_size() {
    let maxp = "<maxp><tableVersion value=\"0x5000\"/><numGlyphs value=\"3\"/></maxp>";
    let hdmx = |sizes: &str, a: &str| format!("{maxp}<hdmx><hdmxData>ppem: {sizes} ; .notdef: 1 1 ; A: {a} ; B: 2 2 ;</hdmxData></hdmx>");
    // Version, two records of 8 bytes, each: size, largest width, the widths, padding.
    let two = [&[0, 0, 0, 2, 0, 0, 0, 8][..], &[9, 5, 1, 5, 2, 0, 0, 0], &[10, 6, 1, 6, 2, 0, 0, 0]].concat();
    assert_eq!(table(&document(&hdmx("10 9", "6 5")), b"hdmx"), two);
    let one = [&[0, 0, 0, 1, 0, 0, 0, 8][..], &[9, 5, 1, 5, 2, 0, 0, 0]].concat();
    assert_eq!(table(&document(&hdmx("9 9", "6 5")), b"hdmx"), one);
    // Each size would keep a copy of the glyph's name.
    let sizes: String = (0..300).map(|i| format!(" {i}")).collect();
    too_large(read(&document(&format!("{maxp}<hdmx><hdmxData>ppem:{sizes} ;</hdmxData></hdmx>"))));
}

/// Records alike in platform, encoding, language and name id are stored in the order of their strings, as fontTools
/// stores them.
#[test]
fn repeated_name_records_are_sorted_by_their_text() {
    let record =
        |text: &str| format!("<namerecord nameID=\"9\" platformID=\"1\" platEncID=\"0\" langID=\"0x0\" unicode=\"True\">{text}</namerecord>");
    let name = table(&document(&format!("<name>{}{}</name>", record("b"), record("a"))), b"name");
    assert_eq!(&name[30..], b"ab");
}

#[test]
fn single_byte_macintosh_names_are_read_and_written() {
    // platEncID, langID, the text and its bytes in that encoding.
    let names =
        [(0u16, 24u16, "Žluť", vec![0xEB, b'l', b'u', 0xE9]), (6, 0, "Αλφα", vec![0xB0, 0xEC, 0xE6, 0xE1]), (7, 0, "Имя", vec![0x88, 0xEC, 0xDF])];
    for (encoding, language, text, bytes) in names {
        let body = format!(
            "<name><namerecord nameID=\"1\" platformID=\"1\" platEncID=\"{encoding}\" langID=\"{language:#x}\" unicode=\"True\">{text}</namerecord></name>"
        );
        let font = read(&document(&body)).unwrap();
        assert_eq!(&font.get(*b"name").unwrap()[18..], bytes, "{text}");
        assert!(dump(&font, &DumpOptions::default()).unwrap().contains(&format!("\n      {text}\n")), "{text}");
    }
}

#[test]
fn east_asian_names_are_read_and_written() {
    // platformID, platEncID, the text and its bytes as CPython encodes them.
    let names: [(u16, u16, &str, &[u8]); 7] = [
        // A wave dash and a half-width katakana, which has one byte.
        (3, 2, "源ノ角 ｱ〜", &[0x8C, 0xB9, 0x83, 0x6D, 0x8A, 0x70, 0x20, 0xB1, 0x81, 0x60]),
        (3, 3, "思源―・", &[0xCB, 0xBC, 0xD4, 0xB4, 0xA1, 0xAA, 0xA1, 0xA4]),
        // Two characters with two codes each.
        (3, 4, "思源／十", &[0xAB, 0xE4, 0xB7, 0xBD, 0xA2, 0x41, 0xA4, 0x51]),
        (3, 5, "본고딕€", &[0xBA, 0xBB, 0xB0, 0xED, 0xB5, 0xF1, 0xA2, 0xE6]),
        (3, 6, "본고딕 ㄱ", &[0xA5, 0xA5, 0x89, 0xA1, 0x97, 0xA2, 0x20, 0x88, 0x41]),
        (1, 1, "源©", &[0x8C, 0xB9, 0xFD]),
        // GB 2312 has a code for ü, which goes before the single byte 0x80 of the Macintosh variant.
        (1, 25, "思ü©", &[0xCB, 0xBC, 0xA8, 0xB9, 0xFD]),
    ];
    for (platform, encoding, text, bytes) in names {
        let body = format!(
            "<name><namerecord nameID=\"1\" platformID=\"{platform}\" platEncID=\"{encoding}\" langID=\"0x0\" unicode=\"True\">{text}</namerecord></name>"
        );
        let font = read(&document(&body)).unwrap();
        assert_eq!(&font.get(*b"name").unwrap()[18..], bytes, "{text}");
        assert!(dump(&font, &DumpOptions::default()).unwrap().contains(&format!("\n      {text}\n")), "{text}");
    }
    // A character the encoding lacks is refused; a lead byte alone is dumped as it is.
    let record = |attributes: &str, text: &str| {
        format!("<name><namerecord nameID=\"1\" platformID=\"3\" platEncID=\"2\" langID=\"0x0\" {attributes}>{text}</namerecord></name>")
    };
    assert!(read(&document(&record("unicode=\"True\"", "본"))).is_err());
    let cut = read(&document(&record("unicode=\"False\"", "&#140;"))).unwrap();
    assert!(dump(&cut, &DumpOptions::default()).unwrap().contains("unicode=\"False\""));
}

#[test]
fn a_glyph_order_that_repeats_a_large_glyph_is_refused() {
    // 65,535 glyphs of 32 KB would take two gigabytes.
    let code = "00".repeat(32_000);
    let glyph = format!(
        "<TTGlyph name=\"A\"><contour><pt x=\"0\" y=\"0\" on=\"1\"/></contour><instructions><bytecode>{code}</bytecode></instructions></TTGlyph>"
    );
    let order = "<GlyphID name=\"A\"/>".repeat(65_535);
    too_large(read(&format!("<ttFont><GlyphOrder>{order}</GlyphOrder><glyf>{glyph}</glyf></ttFont>")));
}

#[test]
fn character_codes_and_glyph_ids_out_of_range_are_refused() {
    let cmap = |format: u8, a: &str, b: &str| {
        let maps = format!("<map code=\"{a}\" name=\"A\"/><map code=\"{b}\" name=\"gid9223372036854775807\"/>");
        let head = format!("cmap_format_{format} platformID=\"3\" platEncID=\"10\" language=\"0\" reserved=\"0\"");
        document(&format!("<cmap><tableVersion version=\"0\"/><{head}>{maps}</cmap_format_{format}></cmap>"))
    };
    for format in [0, 4, 6, 12, 13] {
        assert!(read(&cmap(format, "-9223372036854775807", "9223372036854775807")).is_err(), "format {format}");
        assert!(read(&cmap(format, "1", "2")).is_err(), "format {format}");
    }
    let uvs = |uv: &str| format!("<cmap><tableVersion version=\"0\"/><cmap_format_14 platformID=\"0\" platEncID=\"5\">{uv}</cmap_format_14></cmap>");
    let far = "<map uv=\"9223372036854775807\" uvs=\"0xfe00\"/>".repeat(2);
    assert!(read(&document(&uvs(&far))).is_err());
}

/// One range of default characters holds 256; a longer run takes two, and reads back whole.
#[test]
fn a_long_run_of_default_variation_characters_is_split() {
    let maps: String = (0x4E00..0x4E00 + 300).map(|c| format!("<map uv=\"{c:#x}\" uvs=\"0xfe00\"/>")).collect();
    let maxp = "<maxp><tableVersion value=\"0x5000\"/><numGlyphs value=\"3\"/></maxp>";
    let body = format!("{maxp}<cmap><tableVersion version=\"0\"/><cmap_format_14 platformID=\"0\" platEncID=\"5\">{maps}</cmap_format_14></cmap>");
    let font = read(&document(&body)).unwrap();
    let cmap = font.get(*b"cmap").unwrap();
    // The table header and one record take 12 bytes, the subtable header and its record 21.
    assert_eq!(cmap[33..], [0, 0, 0, 2, 0, 0x4E, 0, 255, 0, 0x4F, 0, 43]);
    let text = dump(&font, &DumpOptions { tables: vec![*b"cmap"], ..DumpOptions::default() }).unwrap();
    assert_eq!(text.matches("<map ").count(), 300);
}

/// An HVAR whose store has `regions` regions of one axis and `rows` rows of the text `row`.
fn hvar(regions: usize, rows: usize, row: &str) -> String {
    let axis = "<VarRegionAxis><StartCoord value=\"0.0\"/><PeakCoord value=\"1.0\"/><EndCoord value=\"1.0\"/></VarRegionAxis>";
    let region = format!("<Region>{axis}</Region>").repeat(regions);
    let indexes: String = (0..regions).map(|i| format!("<VarRegionIndex value=\"{i}\"/>")).collect();
    let items = format!("<Item value=\"{row}\"/>").repeat(rows);
    let data = format!("<VarData><NumShorts value=\"1\"/>{indexes}{items}</VarData>");
    let store = format!("<VarStore Format=\"1\"><Format value=\"1\"/><VarRegionList>{region}</VarRegionList>{data}</VarStore>");
    document(&format!("<HVAR><Version value=\"0x00010000\"/>{store}</HVAR>"))
}

#[test]
fn a_variation_row_has_one_delta_for_each_region() {
    let data = table(&hvar(2, 1, "[300, -4]"), b"HVAR");
    assert!(data.ends_with(&[0x01, 0x2C, 0xFC]), "one word, one byte: {data:x?}");
    for row in ["[300]", "[300, -4, 5]", "[]"] {
        let error = read(&hvar(2, 1, row)).unwrap_err().to_string();
        assert!(error.contains("deltas for 2 regions"), "{row}: {error}");
    }
}

#[test]
fn many_variation_rows_compile_in_linear_time() {
    let text = hvar(1, 60_000, "[1]");
    let start = Instant::now();
    assert!(table(&text, b"HVAR").len() > 120_000);
    assert_quick(start);
}

#[test]
fn an_offset_that_does_not_fit_is_reported_with_its_table() {
    // 8,200 records of 8 bytes put the variation store past the 16-bit offset before them.
    let store = hvar(1, 1, "[1]");
    let store = &store[store.find("<VarStore").unwrap()..store.find("</HVAR>").unwrap()];
    let records = "<ValueRecord><ValueTag value=\"hasc\"/><VarIdx value=\"0\"/></ValueRecord>".repeat(8_200);
    let head = "<Version value=\"0x00010000\"/><Reserved value=\"0\"/><ValueRecordSize value=\"8\"/>";
    let error = read(&document(&format!("<MVAR>{head}{store}{records}</MVAR>"))).unwrap_err().to_string();
    assert!(error.contains("'MVAR'"), "{error}");
}

#[test]
fn a_ligature_of_countless_components_is_refused() {
    let components = "A,".repeat(crate::limits::MAX_LAYOUT_ITEMS);
    let ligature = format!("<LigatureSet glyph=\"A\"><Ligature components=\"{components}\" glyph=\"B\"/></LigatureSet>");
    let lookup = format!("<Lookup><LookupType value=\"4\"/><LookupFlag value=\"0\"/><LigatureSubst Format=\"1\">{ligature}</LigatureSubst></Lookup>");
    let lists = format!("<ScriptList/><FeatureList/><LookupList>{lookup}</LookupList>");
    too_large(read(&document(&format!("<GSUB><Version value=\"0x00010000\"/>{lists}</GSUB>"))));
}

#[test]
fn palette_entry_labels_are_those_of_the_last_element() {
    let labels = |index: u8, value: u16| format!("<paletteEntryLabels><label index=\"{index}\" value=\"{value}\"/></paletteEntryLabels>");
    let palette = "<palette><color value=\"#010203FF\"/><color value=\"#040506FF\"/></palette>";
    let head = "<version value=\"1\"/><numPaletteEntries value=\"2\"/>";
    let cpal = table(&document(&format!("<CPAL>{head}{palette}{}{}</CPAL>", labels(0, 256), labels(1, 257))), b"CPAL");
    assert!(cpal.ends_with(&words(&[0xFFFF, 257])), "{cpal:x?}");
}

// ── Writing ────────────────────────────────────────────────────────────────────────────────────

#[test]
fn substitutions_that_share_one_long_list_are_refused() {
    // One lookup, one multiple substitution, 30,000 glyphs that all become the same 30,000.
    let n = 30_000u16;
    let mut gsub = words(&[1, 0, 10, 12, 14, 0, 0, 1, 4, 2, 0, 1, 8, 1, 0, n]);
    gsub.extend(words(&vec![6 + 2 * n; usize::from(n)]));
    gsub.extend(words(&[n]));
    gsub.extend(words(&vec![1; usize::from(n)]));
    let error = dump_small(*b"GSUB", gsub, &[]).unwrap_err().to_string();
    assert!(error.contains("items decoded"), "{error}");
}

#[test]
fn colour_glyphs_that_share_every_layer_are_written_one_at_a_time() {
    // 60,000 base glyphs of 60,000 layers each: 14 GB if each kept its layers.
    let n = 60_000u16;
    let mut colr = words(&[0, n, 0, 14]);
    colr.extend((14 + 6 * u32::from(n)).to_be_bytes());
    colr.extend(words(&[n]));
    for glyph in 0..n {
        colr.extend(words(&[glyph, 0, n]));
    }
    colr.extend(words(&vec![1; 2 * usize::from(n)]));
    too_large(dump_small(*b"COLR", colr, &[(b"maxp", maxp(2))]));
}

#[test]
fn bitmaps_that_share_one_image_are_written_one_at_a_time() {
    // 20,000 offsets that go from the start of a 1 MB strike to its end and back.
    let count = 20_000usize;
    let size = 1u32 << 20;
    let first = 4 + 4 * (count as u32 + 1);
    let mut strike = words(&[20, 72]);
    for i in 0..=count {
        let offset = if i % 2 == 0 { first } else { size };
        strike.extend(offset.to_be_bytes());
    }
    strike.resize(size as usize, 1);
    let mut sbix = words(&[1, 1, 0, 1, 0, 12]);
    sbix.extend(strike);
    too_large(dump_small(*b"sbix", sbix, &[(b"maxp", maxp(count as u16))]));
}

#[test]
fn variations_of_a_glyph_that_claims_every_point_are_written_one_at_a_time() {
    // The glyph's 12 bytes say 65,535 points; each of its 4,000 delta sets covers them all in 2 KB of packed zeros.
    let glyf = words(&[1, 0, 0, 0, 0, 0xFFFE]);
    let mut head = vec![0u8; 54];
    head[51] = 1;
    let loca = [0u32.to_be_bytes(), (glyf.len() as u32).to_be_bytes()].concat();
    let points = 65_539usize;
    let run = [vec![0x80 | 63; points / 64], vec![0x80 | (points % 64 - 1) as u8]].concat();
    // Every point, then the deltas of x and y.
    let deltas = [vec![0u8], run.clone(), run].concat();
    let tuples = 4_000u16;
    let mut glyph = words(&[tuples, 4 + 6 * tuples]);
    for _ in 0..tuples {
        // The size of the data, an embedded peak with private points, the peak on one axis.
        glyph.extend(words(&[deltas.len() as u16, 0x8000 | 0x2000, 0x4000]));
    }
    for _ in 0..tuples {
        glyph.extend(&deltas);
    }
    let mut gvar = words(&[1, 0, 1, 0]);
    gvar.extend(28u32.to_be_bytes());
    gvar.extend(words(&[1, 1]));
    gvar.extend(28u32.to_be_bytes());
    gvar.extend(0u32.to_be_bytes());
    gvar.extend((glyph.len() as u32).to_be_bytes());
    gvar.extend(glyph);
    let others = [(b"glyf", glyf), (b"loca", loca), (b"head", head), (b"maxp", maxp(1))];
    // Each set takes over 2 MB of text, so a handful passes the budget.
    too_large(dump_of(*b"gvar", gvar, &others, 16 << 20));
}

#[test]
fn language_tags_that_share_their_text_are_written_one_at_a_time() {
    // 65,793 tags of 32,639 characters each: the table's own bytes, all of them ASCII.
    let count = 0x01_0101u32;
    let mut ltag: Vec<u8> = [1u32, 0, count].iter().flat_map(|v| v.to_be_bytes()).collect();
    for _ in 0..count {
        ltag.extend(words(&[0, 0x7F7F]));
    }
    too_large(dump_small(*b"ltag", ltag, &[]));
}

#[test]
fn a_program_of_unclosed_ifs_stops_at_the_budget() {
    // Each line is indented two spaces more than the one before: 40 GB for 200,000.
    let start = Instant::now();
    too_large(dump_small(*b"fpgm", vec![0x58; 200_000], &[]));
    assert_quick(start);
    let text = dump_small(*b"fpgm", vec![0x58, 0x41, 1, 0xFF, 0xFE, 0x59, 0x28], &[]).unwrap();
    let lines: Vec<&str> = text.lines().map(str::trim_end).filter(|l| l.starts_with("      ")).collect();
    let expected =
        ["      IF[ ]\t/* If */", "        NPUSHW[ ]\t/* 1 value pushed */", "        -2", "      EIF[ ]\t/* EndIf */", "      INSTR40[ ]"];
    assert_eq!(lines, expected);
    // A push that runs past the end makes the whole program hex.
    assert!(dump_small(*b"fpgm", vec![0x58, 0xB1, 1], &[]).unwrap().contains("<bytecode>"));
}

#[test]
fn variation_selectors_are_read_in_linear_time() {
    // 200,000 selectors, highest first, without characters.
    let count = 200_000u32;
    let mut cmap = words(&[0, 1, 0, 5, 0, 12, 14]);
    cmap.extend((10 + 11 * count).to_be_bytes());
    cmap.extend(count.to_be_bytes());
    for selector in (0..count).rev() {
        cmap.extend(&selector.to_be_bytes()[1..]);
        cmap.extend([0; 8]);
    }
    let start = Instant::now();
    assert!(dump_small(*b"cmap", cmap, &[(b"maxp", maxp(1))]).is_ok());
    assert_quick(start);
}

/// A CFF table of `glyphs` empty glyphs whose Top DICT names charset `charset` (operator 15), with one string.
fn cff(charset: &[u8], glyphs: u8, string: &[u8]) -> Vec<u8> {
    let index = |items: &[&[u8]]| -> Vec<u8> {
        let mut out = words(&[items.len() as u16]);
        out.push(2);
        let mut at = 1u16;
        out.extend(at.to_be_bytes());
        for item in items {
            at += item.len() as u16;
            out.extend(at.to_be_bytes());
        }
        [out, items.concat()].concat()
    };
    // 28 and two bytes is a 16-bit operand; 17 is CharStrings.
    let build = |at: usize| {
        let top = [charset, &[28], &(at as u16).to_be_bytes(), &[17]].concat();
        [vec![1, 0, 4, 1], index(&[b"T"]), index(&[&top]), index(&[string]), words(&[0])].concat()
    };
    let at = build(0).len();
    let endchar: &[u8] = &[14];
    [build(at), index(&vec![endchar; usize::from(glyphs)])].concat()
}

#[test]
fn glyphs_on_the_expert_charsets_have_names() {
    // Operands 1 and 2 are the bytes 140 and 141.
    let names = |charset: u8, glyphs: u8| {
        let mut font = SfntFont::new(Flavour::Cff);
        font.insert(*b"CFF ", cff(&[charset, 15], glyphs, b"x"));
        glyph_order(&font).unwrap()
    };
    assert_eq!(names(140, 5), [".notdef", "space", "exclamsmall", "Hungarumlautsmall", "dollaroldstyle"]);
    assert_eq!(names(140, 166)[165], "Ydieresissmall");
    assert_eq!(names(141, 5), [".notdef", "space", "dollaroldstyle", "dollarsuperior", "parenleftsuperior"]);
    assert_eq!(names(141, 87)[86], "commainferior");
}

#[test]
fn a_long_string_that_would_name_every_glyph_is_refused() {
    // Format 0 at position 0 of a charset placed after the rest: every glyph is string 391, the font's own.
    let font_with = |string: &[u8]| {
        let glyphs = 200u8;
        // The charset's position takes three bytes whatever it is.
        let at = cff(&[28, 0, 0, 15], glyphs, string).len() as u16;
        let mut table = cff(&[28, at.to_be_bytes()[0], at.to_be_bytes()[1], 15], glyphs, string);
        table.push(0);
        table.extend(words(&vec![391; usize::from(glyphs) - 1]));
        let mut font = SfntFont::new(Flavour::Cff);
        font.insert(*b"CFF ", table);
        font
    };
    let names = glyph_order(&font_with(&[b'x'; 255])).unwrap();
    assert_eq!(names.len(), 200);
    assert!(names[2].ends_with("x.1"));
    too_large(glyph_order(&font_with(&[b'x'; 256])));
}
