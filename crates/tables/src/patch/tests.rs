//! Table patches on fonts built in code.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use read_fonts::types::{Fixed, GlyphId, GlyphId16, NameId, Tag as RTag};
use read_fonts::{FontData, FontRead};
use write_fonts::tables::cmap::Cmap as WCmap;
use write_fonts::tables::fvar::{AxisInstanceArrays, Fvar, InstanceRecord, VariationAxisRecord};
use write_fonts::tables::gpos::{Gpos, PositionLookup, PositionLookupList, PositionSequenceContext};
use write_fonts::tables::layout::{
    CoverageTable, FeatureList, Lookup, LookupFlag, ScriptList, SequenceContext, SequenceContextFormat3, SequenceLookupRecord,
};
use write_fonts::tables::name::{Name, NameRecord};

use super::*;
use crate::sfnt::Flavour;

fn dump<T: write_fonts::FontWrite + write_fonts::validate::Validate>(table: &T) -> Vec<u8> {
    write_fonts::dump_table(table).unwrap()
}

fn with(tables: Vec<(&[u8; 4], Vec<u8>)>) -> SfntFont {
    let mut font = SfntFont::new(Flavour::TrueType);
    for (tag, data) in tables {
        font.insert(*tag, data);
    }
    font
}

/// Each subtable's platform, encoding and (code point, glyph) pairs.
type Subtables = Vec<(u16, u16, Vec<(u32, u32)>)>;

fn mappings(font: &SfntFont) -> Subtables {
    let cmap = read_fonts::tables::cmap::Cmap::read(FontData::new(font.get(*b"cmap").unwrap())).unwrap();
    cmap.encoding_records()
        .iter()
        .map(|r| {
            let sub = r.subtable(cmap.offset_data()).unwrap();
            let m = if matches!(sub, read_fonts::tables::cmap::CmapSubtable::Format14(_)) {
                Vec::new()
            } else {
                // Glyph 0 is format 4's closing 0xFFFF segment, not a mapping.
                sub.iter().map(|(c, g)| (c, g.to_u32())).filter(|(_, g)| *g != 0).collect()
            };
            (r.platform_id() as u16, r.encoding_id(), m)
        })
        .collect()
}

#[test]
fn rebuild_cmap_writes_format_4_and_12_from_the_union() {
    // A Windows BMP subtable only; a code point beyond the BMP lives in a (0, 4) subtable alone.
    let full =
        WCmap::from_mappings([('A', GlyphId::new(1)), ('B', GlyphId::new(5)), ('C', GlyphId::new(2)), ('\u{1F600}', GlyphId::new(3))]).unwrap();
    let font = with(vec![(b"cmap", dump(&full))]);
    let r = rebuild_cmap(&font).unwrap();
    assert_eq!(r.mappings, 4);
    let got = mappings(&r.font);
    let keys: Vec<(u16, u16)> = got.iter().map(|(p, e, _)| (*p, *e)).collect();
    assert_eq!(keys, [(0, 3), (0, 4), (3, 1), (3, 10)]);
    assert_eq!(got[0].2, [(0x41, 1), (0x42, 5), (0x43, 2)], "format 4 maps the BMP, glyph array included");
    assert_eq!(got[1].2.len(), 4, "format 12 maps everything");

    let bmp = WCmap::from_mappings([('A', GlyphId::new(1)), ('B', GlyphId::new(2))]).unwrap();
    let r = rebuild_cmap(&with(vec![(b"cmap", dump(&bmp))])).unwrap();
    let keys: Vec<(u16, u16)> = mappings(&r.font).iter().map(|(p, e, _)| (*p, *e)).collect();
    assert_eq!(keys, [(0, 3), (3, 1)], "no format 12 without code points beyond the BMP");
}

/// A cmap table of subtables given as (platform, encoding, bytes).
fn cmap_of(subtables: &[(u16, u16, &[u8])]) -> Vec<u8> {
    let mut out = vec![0, 0, 0, subtables.len() as u8];
    let mut at = 4 + 8 * subtables.len();
    for (platform, encoding, bytes) in subtables {
        out.extend(platform.to_be_bytes());
        out.extend(encoding.to_be_bytes());
        out.extend((at as u32).to_be_bytes());
        at += bytes.len();
    }
    subtables.iter().for_each(|(_, _, b)| out.extend_from_slice(b));
    out
}

#[test]
fn set_code_points_replaces_the_code_points_of_the_named_glyphs_only() {
    // A Macintosh format 6 subtable (A to glyph 1), and a Windows one: A 1, B 2, C 3.
    let mac: &[u8] = &[0, 6, 0, 12, 0, 0, 0, 0x41, 0, 1, 0, 1];
    let bmp: &[u8] = &[0, 4, 0, 32, 0, 0, 0, 4, 0, 4, 0, 1, 0, 0, 0, 0x43, 0xFF, 0xFF, 0, 0, 0, 0x41, 0xFF, 0xFF, 0xFF, 0xC0, 0, 1, 0, 0, 0, 0];
    let mut maxp = vec![0, 0, 0x50, 0];
    maxp.extend(5u16.to_be_bytes());
    let font = with(vec![(b"cmap", cmap_of(&[(1, 0, mac), (3, 1, bmp)])), (b"maxp", maxp), (b"OS/2", vec![0; 78])]);
    assert_eq!(mappings(&font)[1].2, [(0x41, 1), (0x42, 2), (0x43, 3)], "the fixture");

    // Glyph 1 gets two others, one past the BMP; glyph 4 takes B from glyph 2.
    let out = set_code_points(&font, &[(1, vec![0xC5, 0x1F600]), (4, vec![0x42])]).unwrap();
    let got = mappings(&out);
    let keys: Vec<(u16, u16)> = got.iter().map(|(p, e, _)| (*p, *e)).collect();
    assert_eq!(keys, [(0, 3), (0, 4), (1, 0), (3, 1), (3, 10)]);
    assert_eq!(got[3].2, [(0x42, 4), (0x43, 3), (0xC5, 1)]);
    assert_eq!(got[4].2, [(0x42, 4), (0x43, 3), (0xC5, 1), (0x1F600, 1)]);
    assert_eq!(got[2].2, [(0x41, 1)], "the Macintosh subtable is copied");
    let field = |name: &str| read_field(&out, *b"OS/2", name).unwrap();
    assert_eq!((field("usFirstCharIndex"), field("usLastCharIndex")), (PatchValue::Number(66.0), PatchValue::Number(65535.0)));

    // Without a change the table keeps its bytes; an empty list takes the code points away.
    assert_eq!(set_code_points(&font, &[(1, vec![0x41])]).unwrap(), font);
    assert_eq!(mappings(&set_code_points(&font, &[(3, vec![])]).unwrap()).last().unwrap().2, [(0x41, 1), (0x42, 2)]);

    for bad in
        [vec![(1, vec![0x61]), (2, vec![0x61])], vec![(0, vec![0x61])], vec![(5, vec![0x61])], vec![(1, vec![0xD800])], vec![(1, vec![0xFFFF])]]
    {
        assert!(matches!(set_code_points(&font, &bad), Err(TablesError::BadOptions(_))), "{bad:?}");
    }
}

#[test]
fn set_code_points_adds_unicode_subtables_to_a_symbol_font() {
    // U+F041 to glyph 1, in the symbol encoding only.
    let symbol: &[u8] =
        &[0, 4, 0, 32, 0, 0, 0, 4, 0, 4, 0, 1, 0, 0, 0xF0, 0x41, 0xFF, 0xFF, 0, 0, 0xF0, 0x41, 0xFF, 0xFF, 0x0F, 0xC0, 0, 1, 0, 0, 0, 0];
    let mut maxp = vec![0, 0, 0x50, 0];
    maxp.extend(5u16.to_be_bytes());
    let font = with(vec![(b"cmap", cmap_of(&[(3, 0, symbol)])), (b"maxp", maxp), (b"OS/2", vec![0; 78])]);
    let out = set_code_points(&font, &[(2, vec![0x42])]).unwrap();
    assert_eq!(mappings(&out), [(0, 3, vec![(0x42, 2)]), (3, 0, vec![(0xF041, 1)]), (3, 1, vec![(0x42, 2)])]);
    assert_eq!(set_code_points(&font, &[(2, vec![])]).unwrap(), font);
    assert!(matches!(rebuild_cmap(&font), Err(TablesError::Unsupported(_))), "a rebuild would lose the mapping");
}

#[test]
fn rebuild_cmap_fits_a_large_font_whose_glyph_order_breaks_now_and_then() {
    // 40,000 consecutive code points; the glyph ids skip one every 100, so one run holds 400
    // stretches. A single glyph array for the run would take 80,000 bytes.
    let glyph = |i: u32| 1 + i + i / 100;
    let cmap = WCmap::from_mappings((0..40_000u32).map(|i| (char::from_u32(0x3400 + i).unwrap(), GlyphId::new(glyph(i))))).unwrap();
    let r = rebuild_cmap(&with(vec![(b"cmap", dump(&cmap))])).unwrap();
    let got = mappings(&r.font);
    assert!(got[0].2.iter().copied().eq((0..40_000u32).map(|i| (0x3400 + i, glyph(i)))), "every code point keeps its glyph");
    assert!(r.font.get(*b"cmap").unwrap().len() < 8_000);

    // Short stretches between scattered glyphs share the array; long ones stand alone.
    let glyphs = [9u16, 7, 20, 21, 22, 5, 30, 31, 32, 33, 34, 35, 36, 37, 38, 3, 40, 41, 42, 43, 44];
    let map: std::collections::BTreeMap<u32, u16> = glyphs.iter().enumerate().map(|(i, g)| (0x100 + i as u32, *g)).collect();
    let cmap = WCmap::from_mappings(map.iter().map(|(c, g)| (char::from_u32(*c).unwrap(), GlyphId::new(u32::from(*g))))).unwrap();
    let r = rebuild_cmap(&with(vec![(b"cmap", dump(&cmap))])).unwrap();
    let want: Vec<(u32, u32)> = map.iter().map(|(c, g)| (*c, u32::from(*g))).collect();
    assert_eq!(mappings(&r.font)[0].2, want);
}

#[test]
fn rebuild_cmap_refuses_a_font_without_a_unicode_subtable() {
    let full = WCmap::from_mappings([('A', GlyphId::new(1))]).unwrap();
    let mut cmap = dump(&full);
    // Every record becomes (3, 0), the symbol encoding.
    let records = usize::from(u16::from_be_bytes([cmap[2], cmap[3]]));
    for i in 0..records {
        cmap[4 + 8 * i..8 + 8 * i].copy_from_slice(&[0, 3, 0, 0]);
    }
    let result = rebuild_cmap(&with(vec![(b"cmap", cmap)]));
    assert!(matches!(result, Err(TablesError::Unsupported(_))), "{result:?}");
}

/// 40,000 consecutive code points whose glyph ids jump every 1,000: one segment a run of code
/// points would take 80,000 bytes.
#[test]
fn rebuild_cmap_fits_a_large_map_into_format_4() {
    let map = (0..40_000u32).filter_map(|i| Some((char::from_u32(0x3400 + i)?, GlyphId::new(1 + i + i / 1_000 * 3))));
    let font = with(vec![(b"cmap", dump(&WCmap::from_mappings(map).unwrap()))]);
    let r = rebuild_cmap(&font).unwrap();
    let got = mappings(&r.font);
    assert_eq!(got.iter().map(|(p, e, _)| (*p, *e)).collect::<Vec<_>>(), [(0, 3), (3, 1)]);
    assert_eq!(got[0].2.len(), 40_000);
    assert_eq!(got[0].2.last(), Some(&(0x3400 + 39_999, 1 + 39_999 + 39 * 3)));
}

#[test]
fn rebuild_cmap_reports_many_conflicts_in_linear_time() {
    // Two format 12 subtables over the same 262,136 code points, one glyph apart: every code
    // point conflicts, which a rescan of the report per conflict could not finish.
    let groups = 4u32;
    let run = 65_534u32;
    let format_12 = |first_glyph: u32| {
        let mut t = Vec::new();
        t.extend_from_slice(&12u16.to_be_bytes());
        t.extend_from_slice(&0u16.to_be_bytes());
        t.extend_from_slice(&(16 + 12 * groups).to_be_bytes());
        t.extend_from_slice(&0u32.to_be_bytes());
        t.extend_from_slice(&groups.to_be_bytes());
        for k in 0..groups {
            for v in [k << 16, (k << 16) + run - 1, first_glyph] {
                t.extend_from_slice(&v.to_be_bytes());
            }
        }
        t
    };
    let (a, b) = (format_12(1), format_12(2));
    let mut cmap = Vec::new();
    for v in [0u16, 2] {
        cmap.extend_from_slice(&v.to_be_bytes());
    }
    let first = 4 + 2 * 8u32;
    for (p, e, off) in [(0u16, 4u16, first), (3, 10, first + a.len() as u32)] {
        cmap.extend_from_slice(&p.to_be_bytes());
        cmap.extend_from_slice(&e.to_be_bytes());
        cmap.extend_from_slice(&off.to_be_bytes());
    }
    cmap.extend(a);
    cmap.extend(b);
    let r = rebuild_cmap(&with(vec![(b"cmap", cmap)])).unwrap();
    assert_eq!(r.mappings, (groups * run) as usize);
    assert_eq!(r.conflicts.len(), (groups * run) as usize);
    assert_eq!(r.conflicts[0], CmapConflict { codepoint: 0, kept: 2, dropped: 1 }, "platform 3 wins");
    assert!(r.conflicts.windows(2).all(|w| w[0].codepoint < w[1].codepoint));
}

fn name_font(records: Vec<(u16, u16, u16, u16, &str)>) -> SfntFont {
    let mut recs: Vec<NameRecord> =
        records.into_iter().map(|(p, e, l, id, s)| NameRecord::new(p, e, l, NameId::new(id), s.to_string().into())).collect();
    recs.sort();
    with(vec![(b"name", dump(&Name::new(recs)))])
}

fn names(font: &SfntFont) -> Vec<(u16, u16, String)> {
    let name = read_fonts::tables::name::Name::read(FontData::new(font.get(*b"name").unwrap())).unwrap();
    name.name_record().iter().map(|r| (r.platform_id(), r.name_id().to_u16(), r.string(name.string_data()).unwrap().chars().collect())).collect()
}

#[test]
fn clean_name_records_trims_drops_and_agrees() {
    let font = name_font(vec![
        (1, 0, 0, 1, "Mac Family"),
        (3, 1, 0x409, 1, "  My   Family "),
        (3, 1, 0x409, 2, "Regular\n"),
        (3, 1, 0x409, 3, "   "),
        (3, 1, 0x409, 6, "MyFamily-Regular"),
        (3, 1, 0x407, 6, "Other-Name"),
    ]);
    let r = clean_name_records(&font, &NameOptions::default()).unwrap();
    assert_eq!(r.removed, 2, "the Mac record and the empty one");
    assert_eq!(r.changed, 3);
    assert_eq!(
        names(&r.font),
        [(3, 6, "MyFamily-Regular".into()), (3, 1, "My Family".into()), (3, 2, "Regular".into()), (3, 6, "MyFamily-Regular".into())],
        "records stay sorted by platform, encoding and language (0x407 before 0x409), then name id"
    );
    let keep_mac = clean_name_records(&font, &NameOptions { drop_mac: false }).unwrap();
    assert_eq!(names(&keep_mac.font).first(), Some(&(1, 1, "Mac Family".into())));
}

/// `fvar` and features point to names by number, also to one only a Mac record has.
#[test]
fn a_name_that_only_a_macintosh_record_has_stays() {
    let font = name_font(vec![
        (1, 0, 0, 1, "Family"),
        (1, 0, 0, 300, "Display"),
        (1, 0, 0, 301, "Text"),
        (3, 1, 0x409, 1, "Family"),
        (3, 1, 0x409, 301, " "),
    ]);
    let r = clean_name_records(&font, &NameOptions::default()).unwrap();
    assert_eq!(names(&r.font), [(1, 300, "Display".into()), (1, 301, "Text".into()), (3, 1, "Family".into())]);
}

#[test]
fn a_font_with_only_macintosh_names_keeps_them() {
    let font = name_font(vec![(1, 0, 0, 1, " Mac Family"), (1, 0, 0, 6, "MacFamily")]);
    let r = clean_name_records(&font, &NameOptions::default()).unwrap();
    assert_eq!((r.removed, r.changed), (0, 1));
    assert_eq!(names(&r.font), [(1, 1, "Mac Family".into()), (1, 6, "MacFamily".into())]);
}

fn fvar_font(instances: Vec<(u16, f64, Option<u16>)>) -> SfntFont {
    let axis =
        VariationAxisRecord::new(RTag::new(b"wght"), Fixed::from_f64(100.0), Fixed::from_f64(400.0), Fixed::from_f64(900.0), 0, NameId::new(256));
    let records = instances
        .into_iter()
        .map(|(sub, w, ps)| InstanceRecord {
            subfamily_name_id: NameId::new(sub),
            coordinates: vec![Fixed::from_f64(w)],
            flags: 0,
            post_script_name_id: ps.map(NameId::new),
        })
        .collect();
    let mut font = name_font(vec![(3, 1, 0x409, 2, "Regular"), (3, 1, 0x409, 6, "F-Regular")]);
    font.insert(*b"fvar", dump(&Fvar::new(AxisInstanceArrays::new(vec![axis], records))));
    font
}

#[test]
fn clean_instances_sorts_dedupes_and_names_the_default() {
    let font = fvar_font(vec![(258, 700.0, Some(259)), (257, 400.0, Some(260)), (258, 700.0, Some(259)), (261, 100.0, Some(0xFFFF))]);
    let r = clean_instances(&font).unwrap();
    assert_eq!(r.removed, 1);
    assert!(r.reordered);
    assert!(r.dropped_postscript_names, "one record lacks a PostScript name, so none keep one");
    let fvar = read_fonts::tables::fvar::Fvar::read(FontData::new(r.font.get(*b"fvar").unwrap())).unwrap();
    let got: Vec<(u16, f64, bool)> = fvar
        .instances()
        .unwrap()
        .iter()
        .map(|i| {
            let i = i.unwrap();
            (i.subfamily_name_id.to_u16(), i.coordinates.first().unwrap().get().to_f64(), i.post_script_name_id.is_some())
        })
        .collect();
    assert_eq!(got, [(261, 100.0, false), (2, 400.0, false), (258, 700.0, false)]);
    let again = clean_instances(&r.font).unwrap();
    assert_eq!(again.font, r.font, "a clean table is left as it is");
}

#[test]
fn recompile_layout_turns_contextual_into_chained_positioning() {
    let rule = SequenceContextFormat3::new(vec![CoverageTable::format_1(vec![GlyphId16::new(1)])], vec![SequenceLookupRecord::new(0, 1)]);
    let ctx = PositionSequenceContext::from(SequenceContext::Format3(rule));
    let lookups = PositionLookupList::new(vec![PositionLookup::Contextual(Lookup::new(LookupFlag::empty(), vec![ctx]))]);
    let gpos = Gpos::new(ScriptList::new(vec![]), FeatureList::new(vec![]), lookups);
    let font = with(vec![(b"GPOS", dump(&gpos))]);
    let (out, converted) = recompile_layout(&font).unwrap();
    assert_eq!(converted, [0]);
    let read = read_fonts::tables::gpos::Gpos::read(FontData::new(out.get(*b"GPOS").unwrap())).unwrap();
    let lookup = read.lookup_list().unwrap().lookups().get(0).unwrap();
    assert_eq!(lookup.lookup_type(), 8);
    let (again, none) = recompile_layout(&out).unwrap();
    assert!(none.is_empty());
    assert_eq!(again, out);
}

#[test]
fn patch_table_and_os2_upgrade_write_fields_in_place() {
    let mut os2 = vec![0u8; 78];
    os2[2] = 0x01; // xAvgCharWidth 256
    let font = with(vec![(b"OS/2", os2.clone())]);
    let patched = patch_table(&font, &PatchOptions { table: *b"OS/2", fields: vec![("xAvgCharWidth".into(), PatchValue::Number(500.0))] }).unwrap();
    assert_eq!(read_field(&patched, *b"OS/2", "xAvgCharWidth").unwrap(), PatchValue::Number(500.0));
    assert!(
        patch_table(&font, &PatchOptions { table: *b"OS/2", fields: vec![("sxHeight".into(), PatchValue::Number(1.0))] }).is_err(),
        "version 0 has no sxHeight"
    );
    assert!(patch_table(&font, &PatchOptions { table: *b"OS/2", fields: vec![("xAvgCharWidth".into(), PatchValue::Number(0.5))] }).is_err());

    let fill = Os2Upgrade { code_page_range: [1, 0], x_height: 500, cap_height: 700, default_char: 0, break_char: 32, max_context: 2 };
    let up = raise_os2_version(&font, 4, &fill).unwrap();
    let data = up.get(*b"OS/2").unwrap();
    assert_eq!(data.len(), 96);
    assert_eq!(read_field(&up, *b"OS/2", "sCapHeight").unwrap(), PatchValue::Number(700.0));
    assert_eq!(read_field(&up, *b"OS/2", "ulCodePageRange1").unwrap(), PatchValue::Number(1.0));
    assert_eq!(&data[2..4], &os2[2..4], "older fields keep their bytes");
    assert_eq!(raise_os2_version(&up, 2, &fill).unwrap(), up, "never lowered");
}

#[test]
fn name_records_sharing_one_long_string_are_refused_quickly() {
    // 65,535 records, each pointing at the same 65,535 bytes: 4.3 GB of strings. The storage
    // starts inside the records, as a 16-bit offset must.
    let count = 65_535u16;
    let mut name = Vec::new();
    for v in [0u16, count, 6] {
        name.extend_from_slice(&v.to_be_bytes());
    }
    for i in 0..count {
        for v in [3u16, 1, 0x409, i, 0xFFFF, 0] {
            name.extend_from_slice(&v.to_be_bytes());
        }
    }
    let font = with(vec![(b"name", name)]);
    let r = clean_name_records(&font, &NameOptions::default());
    assert!(matches!(r, Err(crate::TablesError::TooLarge { .. })), "{r:?}");
}

#[test]
fn append_prep_searches_a_long_program_in_linear_time() {
    // 16 MB of zeros and 64 KB of zeros ending in 1: comparing the code at every offset of the
    // program would take about 10^12 steps.
    let mut code = vec![0u8; 64 << 10];
    *code.last_mut().unwrap() = 1;
    let font = with(vec![(b"prep", vec![0u8; 16 << 20])]);
    let r = append_prep(&font, &code, 0);
    assert!(matches!(r, Err(crate::TablesError::TooLarge { .. })), "{r:?}");

    let mut prep = vec![0xB0, 0x05];
    prep.extend_from_slice(&[0, 0, 1, 0, 0, 1, 2]);
    let font = with(vec![(b"prep", prep.clone())]);
    let (same, appended) = append_prep(&font, &[0, 1, 0, 0, 1, 2], 0).unwrap();
    assert!(!appended && same == font, "the program already holds the code");
    let (more, appended) = append_prep(&font, &[0, 1, 0, 1], 0).unwrap();
    assert!(appended);
    assert_eq!(more.get(*b"prep").unwrap().len(), prep.len() + 4);
}
