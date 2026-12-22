//! The structured, variation and colour tables against `ttx`'s compiler. Each input
//! (`testdata/<name>.ttx`) is made of the table elements the writer tests store, under a glyph
//! order; `testdata/<name>.digest` holds the length and SHA-256 of each table fontTools 4.66.1
//! compiles from it (`testdata/oracle.py`). On a mismatch the test prints our bytes as hex.
#![allow(clippy::string_slice)]

use read_fonts::FontRead;

use crate::sfnt::{Flavour, SfntFont};
use crate::ttx::oracle_digest::{assert_table, expected};
use crate::ttx::{DumpOptions, ImportOptions, dump, import};

const LAYOUT: (&str, &str) = (include_str!("testdata/layout.ttx"), include_str!("testdata/layout.digest"));
const VARIABLE: (&str, &str) = (include_str!("testdata/variable.ttx"), include_str!("testdata/variable.digest"));
const VAR: (&str, &str) = (include_str!("testdata/var.ttx"), include_str!("testdata/var.digest"));
const COLOR: (&str, &str) = (include_str!("testdata/color.ttx"), include_str!("testdata/color.digest"));
const GVAR: (&str, &str) = (include_str!("testdata/gvar.ttx"), include_str!("testdata/gvar.digest"));
const KERN: (&str, &str) = (include_str!("testdata/kern.ttx"), include_str!("testdata/kern.digest"));
const APPLE_KERN: (&str, &str) = (include_str!("testdata/apple_kern.ttx"), include_str!("testdata/apple_kern.digest"));

fn read(text: &str) -> SfntFont {
    import(SfntFont::new(Flavour::TrueType), text, &ImportOptions::default()).unwrap()
}

fn assert_compiles_as_ttx((text, digest): (&str, &str)) {
    let font = read(text);
    let want = expected(digest);
    for (tag, len, sha) in &want {
        let got = font.get(*tag).unwrap_or_else(|| panic!("no '{}' table", String::from_utf8_lossy(tag)));
        assert_table(tag, got, *len, sha);
    }
    assert_eq!(font.tables.len(), want.len(), "no other tables");
}

#[test]
fn layout_tables_compile_as_ttx_compiles() {
    assert_compiles_as_ttx(LAYOUT);
}

#[test]
fn variable_layout_tables_compile_as_ttx_compiles() {
    assert_compiles_as_ttx(VARIABLE);
}

#[test]
fn variation_stores_compile_as_ttx_compiles() {
    assert_compiles_as_ttx(VAR);
}

#[test]
fn colour_tables_compile_as_ttx_compiles() {
    assert_compiles_as_ttx(COLOR);
}

#[test]
fn glyph_and_control_value_variations_compile_as_ttx_compiles() {
    // The outlines and control values are there for their counts; only the variations count.
    let (text, digest) = GVAR;
    let font = read(text);
    for (tag, len, sha) in &expected(digest) {
        assert_table(tag, font.get(*tag).unwrap(), *len, sha);
    }
}

#[test]
fn kerning_tables_compile_as_ttx_compiles() {
    assert_compiles_as_ttx(KERN);
    assert_compiles_as_ttx(APPLE_KERN);
}

#[test]
fn our_layout_dump_reads_back_to_the_same_tables() {
    for (text, _) in [LAYOUT, VARIABLE, VAR, COLOR, KERN, APPLE_KERN] {
        let mut font = read(text);
        // A maxp (version 0.5) gives the dump a glyph count to name the glyphs by.
        let glyphs = u8::try_from(text.matches("<GlyphID ").count()).unwrap();
        font.insert(*b"maxp", vec![0, 0, 0x50, 0, 0, glyphs]);
        let dumped = dump(&font, &DumpOptions::default()).unwrap();
        let again = read(&dumped);
        for (tag, data) in &font.tables {
            assert_eq!(again.get(*tag), Some(&data[..]), "table '{}'", String::from_utf8_lossy(tag));
        }
    }
}

/// A GSUB with one lookup of type `lookup_type` holding a ligature subtable.
fn gsub(lookup_type: u8, extra: &str) -> String {
    format!(
        r#"<ttFont>
  <GlyphOrder><GlyphID id="0" name=".notdef"/><GlyphID id="1" name="f"/><GlyphID id="2" name="i"/><GlyphID id="3" name="f_i"/></GlyphOrder>
  <GSUB>
    <Version value="0x00010000"/>
    <ScriptList/>
    <FeatureList/>
    <LookupList>
      <Lookup index="0">
        <LookupType value="{lookup_type}"/>
        <LookupFlag value="0"/>
        <LigatureSubst index="0" Format="1">
          <LigatureSet glyph="f"><Ligature components="i" glyph="f_i"/></LigatureSet>
        </LigatureSubst>
        {extra}
      </Lookup>
    </LookupList>
  </GSUB>
</ttFont>"#
    )
}

#[test]
fn a_ligature_lookup_compiles_as_ttx_compiles() {
    let font = read(&gsub(4, ""));
    let hex: String = font.get(*b"GSUB").unwrap().iter().map(|b| format!("{b:02x}")).collect();
    // As fontTools compiles it: the empty script and feature lists are not shared, and the
    // ligature subtable's coverage comes after its ligature set.
    assert_eq!(hex, "00010000000a000c000e00000000000100040004000000010008000100120001000800010004000300020002000100010001");
}

#[test]
fn a_subtable_of_another_lookup_type_is_refused() {
    let err = import(SfntFont::new(Flavour::TrueType), &gsub(1, ""), &ImportOptions::default()).unwrap_err();
    assert!(err.to_string().contains("LookupType"), "{err}");
}

#[test]
fn an_unknown_field_is_refused() {
    let err = import(SfntFont::new(Flavour::TrueType), &gsub(4, "<Bogus value=\"1\"/>"), &ImportOptions::default()).unwrap_err();
    assert!(err.to_string().contains("Bogus"), "{err}");
}

/// A TTX font of glyphs `g1`…`g300` whose GPOS has one pair-positioning lookup holding
/// `subtables`.
fn gpos(subtables: &str) -> String {
    let order: String = (1..=300).map(|i| format!(r#"<GlyphID id="{i}" name="g{i}"/>"#)).collect();
    format!(
        r#"<ttFont>
  <GlyphOrder><GlyphID id="0" name=".notdef"/>{order}</GlyphOrder>
  <GPOS>
    <Version value="0x00010000"/>
    <ScriptList/>
    <FeatureList/>
    <LookupList>
      <Lookup index="0">
        <LookupType value="2"/>
        <LookupFlag value="0"/>
        {subtables}
      </Lookup>
    </LookupList>
  </GPOS>
</ttFont>"#
    )
}

/// A format 1 pair-positioning subtable: one pair set per first glyph, each kerning against
/// `g1`…`g{seconds}` by its own value.
fn pair_pos_1(firsts: std::ops::RangeInclusive<u32>, seconds: u32, value: impl Fn(u32) -> i64) -> String {
    let coverage: String = firsts.clone().map(|g| format!(r#"<Glyph value="g{g}"/>"#)).collect();
    let sets: String = firsts
        .map(|g| {
            let records: String = (1..=seconds)
                .map(|s| format!(r#"<PairValueRecord><SecondGlyph value="g{s}"/><Value1 XAdvance="{}"/></PairValueRecord>"#, value(g)))
                .collect();
            format!("<PairSet>{records}</PairSet>")
        })
        .collect();
    format!(r#"<PairPos Format="1"><Coverage>{coverage}</Coverage><ValueFormat1 value="4"/><ValueFormat2 value="0"/>{sets}</PairPos>"#)
}

fn u16_at(data: &[u8], at: usize) -> usize {
    usize::from(u16::from_be_bytes([data[at], data[at + 1]]))
}

/// The GPOS of `font`, the lookup type of its first lookup read with read-fonts, and the
/// pair-positioning subtable inside each of that lookup's extension subtables, as offsets into
/// the table.
fn extension_subtables(font: &SfntFont) -> (Vec<u8>, u16, Vec<usize>) {
    let data = font.get(*b"GPOS").unwrap().to_vec();
    let gpos = read_fonts::tables::gpos::Gpos::read(read_fonts::FontData::new(&data)).unwrap();
    let lookup_type = gpos.lookup_list().unwrap().lookups().get(0).unwrap().lookup_type();
    let list = u16_at(&data, 8);
    let lookup = list + u16_at(&data, list + 2);
    let count = u16_at(&data, lookup + 4);
    let subtables = (0..count)
        .map(|i| {
            let ext = lookup + u16_at(&data, lookup + 6 + 2 * i);
            assert_eq!(u16_at(&data, ext), 1, "extension format");
            assert_eq!(u16_at(&data, ext + 2), 2, "the extension holds pair positioning");
            let offset = u32::from_be_bytes([data[ext + 4], data[ext + 5], data[ext + 6], data[ext + 7]]);
            ext + usize::try_from(offset).unwrap()
        })
        .collect();
    (data, lookup_type, subtables)
}

/// The first glyph of a subtable's coverage: at the same place in format 1 (the glyph array) and
/// format 2 (the first range's start).
fn first_covered(data: &[u8], subtable: usize) -> usize {
    u16_at(data, subtable + u16_at(data, subtable + 2) + 4)
}

#[test]
fn a_lookup_whose_subtables_pass_16_bit_offsets_becomes_an_extension_lookup() {
    // 100 subtables of about 800 bytes each: the last lies past 65,535 bytes from its lookup.
    let subtables: String = (1..=100).map(|i| pair_pos_1(1..=1, 200, |_| -i64::from(i))).collect();
    let font = read(&gpos(&subtables));
    let (_, lookup_type, subtables) = extension_subtables(&font);
    assert_eq!(lookup_type, 9);
    assert_eq!(subtables.len(), 100);
}

#[test]
fn a_pair_positioning_subtable_that_overflows_by_itself_is_split() {
    // 300 pair sets of 242 bytes: the last lies past 65,535 bytes from the subtable.
    let font = read(&gpos(&pair_pos_1(1..=300, 60, |g| -i64::from(g))));
    let (data, lookup_type, subtables) = extension_subtables(&font);
    assert_eq!(lookup_type, 9);
    assert_eq!(subtables.len(), 2);
    assert_eq!(first_covered(&data, subtables[0]), 1);
    assert_eq!(first_covered(&data, subtables[1]), 151);
    assert_eq!(u16_at(&data, subtables[1] + 8), 150, "the second half's pair set count");
}

#[test]
fn a_class_pair_positioning_subtable_that_overflows_by_itself_is_split_by_class() {
    // 180 × 190 class records of 2 bytes: the coverage and class definitions after them lie past
    // 65,535 bytes. g180 is covered without a class (class 0).
    let coverage: String = (1..=180).map(|g| format!(r#"<Glyph value="g{g}"/>"#)).collect();
    let first: String = (1..180).map(|g| format!(r#"<ClassDef glyph="g{g}" class="{g}"/>"#)).collect();
    let second: String = (1..190).map(|g| format!(r#"<ClassDef glyph="g{g}" class="{g}"/>"#)).collect();
    let row: String = (0..190).map(|c| format!(r#"<Class2Record><Value1 XAdvance="{}"/></Class2Record>"#, -c)).collect();
    let records: String = (0..180).map(|_| format!("<Class1Record>{row}</Class1Record>")).collect();
    let subtable = format!(
        r#"<PairPos Format="2"><Coverage>{coverage}</Coverage><ValueFormat1 value="4"/><ValueFormat2 value="0"/><ClassDef1>{first}</ClassDef1><ClassDef2>{second}</ClassDef2>{records}</PairPos>"#
    );
    let font = read(&gpos(&subtable));
    let (data, lookup_type, subtables) = extension_subtables(&font);
    assert_eq!(lookup_type, 9);
    assert_eq!(subtables.len(), 2);
    // The first half keeps classes 0-89 (g1-g89 and the classless g180), the second takes
    // classes 90-179 (g90-g179), numbered from 0.
    assert_eq!(first_covered(&data, subtables[0]), 1);
    assert_eq!(first_covered(&data, subtables[1]), 90);
    for (subtable, class1_count) in subtables.iter().zip([90, 90]) {
        assert_eq!(u16_at(&data, subtable + 12), class1_count);
        assert_eq!(u16_at(&data, subtable + 14), 190);
    }
}

/// 8,200 value records of 8 bytes put the variation store past the 16-bit offset to it.
#[test]
fn an_overflow_in_another_table_names_the_table() {
    let records: String =
        (0..8_200).map(|i| format!("<ValueRecord index=\"{i}\"><ValueTag value=\"hasc\"/><VarIdx value=\"0\"/></ValueRecord>")).collect();
    let text = format!(
        "<ttFont sfntVersion=\"\\x00\\x01\\x00\\x00\" ttLibVersion=\"4.66\"><GlyphOrder><GlyphID id=\"0\" name=\".notdef\"/></GlyphOrder><MVAR><Version value=\"0x00010000\"/><Reserved value=\"0\"/>\
         <ValueRecordSize value=\"8\"/><VarStore Format=\"1\"><Format value=\"1\"/><VarRegionList></VarRegionList></VarStore>{records}</MVAR></ttFont>"
    );
    let err = import(SfntFont::new(Flavour::TrueType), &text, &ImportOptions::default()).unwrap_err().to_string();
    assert!(err.contains("'MVAR'") && err.contains("offset"), "{err}");
}

/// A layout table of one lookup of `lookup_type` holding `subtable`, over 300 glyphs.
fn one_lookup(table: &str, lookup_type: u16, subtable: &str) -> String {
    let order: String = (1..=300).map(|i| format!(r#"<GlyphID id="{i}" name="g{i}"/>"#)).collect();
    format!(
        r#"<ttFont><GlyphOrder><GlyphID id="0" name=".notdef"/>{order}</GlyphOrder><{table}><Version value="0x00010000"/><ScriptList/><FeatureList/><LookupList><Lookup index="0"><LookupType value="{lookup_type}"/><LookupFlag value="0"/>{subtable}</Lookup></LookupList></{table}></ttFont>"#
    )
}

/// The first lookup's subtables, which must all be extension subtables of type `inner`, as
/// offsets into the table.
fn extended(data: &[u8], inner: usize) -> Vec<usize> {
    let list = u16_at(data, 8);
    let lookup = list + u16_at(data, list + 2);
    (0..u16_at(data, lookup + 4))
        .map(|i| {
            let ext = lookup + u16_at(data, lookup + 6 + 2 * i);
            assert_eq!(u16_at(data, ext + 2), inner, "the type inside the extension");
            ext + usize::try_from(u32::from_be_bytes([data[ext + 4], data[ext + 5], data[ext + 6], data[ext + 7]])).unwrap()
        })
        .collect()
}

#[test]
fn substitution_subtables_that_overflow_by_themselves_are_split_in_halves() {
    // Every entry differs from every other, so nothing is shared, and all of them pass 65,535
    // bytes while each half fits.
    let multiple: String = (1..=300).map(|g| format!(r#"<Substitution in="g{g}" out="g{g}{}"/>"#, ",g1".repeat(199))).collect();
    let alternate: String = (1..=300)
        .map(|g| format!(r#"<AlternateSet glyph="g{g}"><Alternate glyph="g{g}"/>{}</AlternateSet>"#, r#"<Alternate glyph="g1"/>"#.repeat(199)))
        .collect();
    let ligature: String = (1..=300)
        .map(|g| {
            let ligatures: String = (1..=40).map(|l| format!(r#"<Ligature components="g{l}" glyph="g{g}"/>"#)).collect();
            format!(r#"<LigatureSet glyph="g{g}">{ligatures}</LigatureSet>"#)
        })
        .collect();
    for (name, lookup_type, entries) in [("MultipleSubst", 2, multiple), ("AlternateSubst", 3, alternate), ("LigatureSubst", 4, ligature)] {
        let font = read(&one_lookup("GSUB", lookup_type, &format!(r#"<{name} Format="1">{entries}</{name}>"#)));
        let data = font.get(*b"GSUB").unwrap();
        let subtables = extended(data, usize::from(lookup_type));
        assert_eq!(subtables.len(), 2, "{name}");
        for at in subtables {
            assert_eq!(u16_at(data, at + 4), 150, "{name}: the sets of one half");
        }
    }
}

#[test]
fn a_mark_to_base_subtable_that_overflows_by_itself_is_split_by_mark_class() {
    // 200 classes over 100 bases, every anchor its own: halves still overflow, quarters fit.
    let anchor = |name: &str, extra: &str, x: u32, y: u32| {
        format!(r#"<{name}{extra} Format="1"><XCoordinate value="{x}"/><YCoordinate value="{y}"/></{name}>"#)
    };
    let glyphs = |range: std::ops::RangeInclusive<u32>| range.map(|g| format!(r#"<Glyph value="g{g}"/>"#)).collect::<String>();
    let marks: String =
        (0..200).map(|c| format!(r#"<MarkRecord index="{c}"><Class value="{c}"/>{}</MarkRecord>"#, anchor("MarkAnchor", "", c, 1))).collect();
    let bases: String = (0..100)
        .map(|b| {
            let anchors: String = (0..200).map(|c| anchor("BaseAnchor", &format!(r#" index="{c}""#), c, 100 + b)).collect();
            format!(r#"<BaseRecord index="{b}">{anchors}</BaseRecord>"#)
        })
        .collect();
    let subtable = format!(
        r#"<MarkBasePos Format="1"><MarkCoverage>{}</MarkCoverage><BaseCoverage>{}</BaseCoverage><MarkArray>{marks}</MarkArray><BaseArray>{bases}</BaseArray></MarkBasePos>"#,
        glyphs(1..=200),
        glyphs(201..=300)
    );
    let font = read(&one_lookup("GPOS", 4, &subtable));
    let data = font.get(*b"GPOS").unwrap();
    let subtables = extended(data, 4);
    assert_eq!(subtables.len(), 4);
    for (i, at) in subtables.into_iter().enumerate() {
        assert_eq!(u16_at(data, at + 6), 50, "classes of piece {i}");
        // The marks of the piece: 50 glyphs from g1, g51, g101 and g151.
        let coverage = at + u16_at(data, at + 2);
        // Both coverage formats put their first glyph here.
        let first = u16_at(data, coverage + 4);
        assert_eq!(first, 1 + 50 * i);
    }
}
