//! `MATH`, `BASE` and `JSTF` in a new order.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use write_fonts::tables::base::{Axis, Base, BaseCoord, BaseScript, BaseScriptList, BaseScriptRecord, BaseTagList, BaseValues};
use write_fonts::tables::layout::CoverageTable;
use write_fonts::tables::math as wm;
use write_fonts::types::{FWord, GlyphId16, Tag as OtTag, UfWord};

use super::*;

/// Glyph 1 grows into 1, 4 and 3, and into an assembly of 5 and 2; glyph 5 into 5 and 2.
fn math_table() -> Vec<u8> {
    let g = GlyphId16::new;
    let value = |v: i16| wm::MathValueRecord::new(FWord::new(v), None);
    let variant = |id: u16, advance: u16| wm::MathGlyphVariantRecord::new(g(id), UfWord::new(advance));
    let part = |id: u16| wm::GlyphPartRecord::new(g(id), UfWord::new(0), UfWord::new(10), UfWord::new(300), wm::PartFlags::from_bits_truncate(0));
    let italics = wm::MathItalicsCorrectionInfo::new(CoverageTable::format_1(vec![g(1), g(3), g(4)]), vec![value(10), value(30), value(40)]);
    let accents = wm::MathTopAccentAttachment::new(CoverageTable::format_1(vec![g(2), g(5)]), vec![value(200), value(500)]);
    let one = wm::MathGlyphConstruction::new(
        Some(wm::GlyphAssembly::new(value(0), vec![part(5), part(2)])),
        vec![variant(1, 700), variant(4, 900), variant(3, 1100)],
    );
    let five = wm::MathGlyphConstruction::new(None, vec![variant(5, 500), variant(2, 800)]);
    let variants = wm::MathVariants::new(UfWord::new(5), Some(CoverageTable::format_1(vec![g(1), g(5)])), None, vec![one, five], vec![]);
    let info = wm::MathGlyphInfo::new(Some(italics), Some(accents), Some(CoverageTable::format_1(vec![g(3), g(4)])), None);
    write_fonts::dump_table(&wm::Math::new(wm::MathConstants::default(), info, variants)).unwrap()
}

/// A glyph, its variants with their advances, and its assembly parts.
type Construction = (u16, Vec<(u16, u16)>, Vec<u16>);

/// The table's glyphs by the ids of the original order: italics, accents, extended shapes, and
/// each construction's variants and parts. Every list is sorted by the original id.
#[derive(Debug, PartialEq)]
struct MathView {
    italics: Vec<(u16, i16)>,
    accents: Vec<(u16, i16)>,
    extended: Vec<u16>,
    constructions: Vec<Construction>,
}

fn math_view(bytes: &[u8], order: &Order) -> MathView {
    let m: wm::Math = read_fonts::tables::math::Math::read(FontData::new(bytes)).unwrap().to_owned_table();
    let old = |g: GlyphId16| order.new_to_old[usize::from(g.to_u16())];
    let glyphs = |c: &CoverageTable| -> Vec<u16> {
        let new: Vec<u16> = c.iter().map(|g| g.to_u16()).collect();
        assert!(new.windows(2).all(|w| w[0] < w[1]), "a coverage table is sorted: {new:?}");
        c.iter().map(old).collect()
    };
    let values = |c: &CoverageTable, records: &[wm::MathValueRecord]| -> Vec<(u16, i16)> {
        let mut out: Vec<(u16, i16)> = glyphs(c).into_iter().zip(records.iter().map(|r| r.value.to_i16())).collect();
        out.sort();
        out
    };
    let info = &m.math_glyph_info;
    let italics = info.math_italics_correction_info.as_ref().unwrap();
    let accents = info.math_top_accent_attachment.as_ref().unwrap();
    let mut extended = glyphs(info.extended_shape_coverage.as_ref().unwrap());
    extended.sort();
    let v = &m.math_variants;
    let mut constructions: Vec<Construction> = glyphs(v.vert_glyph_coverage.as_ref().unwrap())
        .into_iter()
        .zip(&v.vert_glyph_constructions)
        .map(|(g, c)| {
            let variants = c.math_glyph_variant_records.iter().map(|r| (old(r.variant_glyph), r.advance_measurement.to_u16())).collect();
            let parts = c.glyph_assembly.as_ref().map(|a| a.part_records.iter().map(|p| old(p.glyph_id)).collect()).unwrap_or_default();
            (g, variants, parts)
        })
        .collect();
    constructions.sort();
    MathView {
        italics: values(&italics.coverage, &italics.italics_correction),
        accents: values(&accents.top_accent_coverage, &accents.top_accent_attachment),
        extended,
        constructions,
    }
}

#[test]
fn math_variants_and_values_stay_with_their_glyphs() {
    let table = math_table();
    let before = math_view(&table, &Order::new((0..6).collect()));
    assert_eq!(before.constructions[0], (1, vec![(1, 700), (4, 900), (3, 1100)], vec![5, 2]));
    for new_to_old in [vec![0, 5, 4, 3, 2, 1], vec![0, 3, 1, 5, 2, 4]] {
        let order = Order::new(new_to_old);
        let there = math(&table, &order).unwrap();
        assert_ne!(there, table);
        assert_eq!(math_view(&there, &order), before);
        assert_eq!(math(&there, &order.inverse()).unwrap(), table, "the inverse order restores the table");
    }
    assert!(math(&table, &Order::new(vec![0, 2, 1])).is_err(), "glyphs past the glyph count");
}

#[test]
fn base_reference_glyphs_follow() {
    let values = BaseValues::new(0, vec![BaseCoord::format_1(-120), BaseCoord::format_2(30, 2, 7)]);
    let script = BaseScriptRecord::new(OtTag::new(b"latn"), BaseScript::new(Some(values), None, vec![]));
    let tags = BaseTagList::new(vec![OtTag::new(b"ideo"), OtTag::new(b"romn")]);
    let table = write_fonts::dump_table(&Base::new(Some(Axis::new(Some(tags), BaseScriptList::new(vec![script]))), None)).unwrap();
    let order = Order::new(vec![0, 3, 1, 5, 2, 4]);
    let there = base(&table, &order).unwrap();
    let moved: Base = read_fonts::tables::base::Base::read(FontData::new(&there)).unwrap().to_owned_table();
    let axis = moved.horiz_axis.as_ref().unwrap();
    let script = &axis.base_script_list.base_script_records[0].base_script;
    let BaseCoord::Format2(coord) = &*script.base_values.as_ref().unwrap().base_coords[1] else { panic!("format 2") };
    assert_eq!((coord.coordinate, coord.reference_glyph, coord.base_coord_point), (30, 4, 7), "glyph 2 is glyph 4 now");
    assert_eq!(base(&there, &order.inverse()).unwrap(), table);
}

/// One script with the extender glyphs 1 and 3, whose only priority has a lookup that moves
/// glyph 2 when a line shrinks.
fn jstf_table() -> Vec<u8> {
    let mut out = Vec::new();
    let mut words = |values: &[u16]| values.iter().for_each(|v| put_u16(&mut out, *v));
    words(&[1, 0, 1]);
    words(&[0x6C61, 0x746E, 12]);
    // The script at 12: extenders, default language system, no others.
    words(&[6, 12, 0]);
    words(&[2, 1, 3]);
    // The language system at 24, its priority at 28.
    words(&[1, 4]);
    words(&[0, 0, 0, 0, 20, 0, 0, 0, 0, 0]);
    // The lookup list at 48: a single positioning of glyph 2 by 50.
    words(&[1, 4]);
    words(&[1, 0, 1, 8]);
    words(&[1, 8, 4, 50]);
    words(&[1, 1, 2]);
    out
}

#[test]
fn justification_glyphs_and_lookups_follow() {
    let table = jstf_table();
    let order = Order::new(vec![0, 3, 1, 5, 2, 4]);
    let there = jstf(&table, &order).unwrap();
    let d = Data::new(JSTF, &there);
    assert_eq!((d.u16(20).unwrap(), d.u16(22).unwrap()), (1, 2), "the extenders 3 and 1, sorted by their new ids");
    let list = 28 + usize::from(d.u16(36).unwrap());
    let gpos: write_fonts::tables::gpos::Gpos =
        read_fonts::tables::gpos::Gpos::read(FontData::new(&as_gpos(&there[list..]))).unwrap().to_owned_table();
    let write_fonts::tables::gpos::PositionLookup::Single(lookup) = &*gpos.lookup_list.lookups[0] else { panic!("a single positioning") };
    let write_fonts::tables::gpos::SinglePos::Format1(pos) = &*lookup.subtables[0] else { panic!("format 1") };
    assert_eq!(pos.coverage.iter().map(|g| g.to_u16()).collect::<Vec<_>>(), [4], "glyph 2 is glyph 4 now");
    assert_eq!(pos.value_record.x_advance, Some(50));

    let back = jstf(&there, &order.inverse()).unwrap();
    assert_eq!(jstf(&jstf(&back, &order).unwrap(), &order.inverse()).unwrap(), back, "going back and forth does not grow the table");
    assert_eq!(back[..28], table[..28]);
}

/// One priority whose `GSUB` and `GPOS` lists of lookups to turn on when a line shrinks are one list (lookups 0 and 3),
/// with another `GSUB` list (lookup 1) to turn off when it grows.
fn jstf_lookups() -> Vec<u8> {
    let mut out = Vec::new();
    let mut words = |values: &[u16]| values.iter().for_each(|v| put_u16(&mut out, *v));
    words(&[1, 0, 1]);
    words(&[0x6C61, 0x746E, 12]);
    // The script at 12, its default language system at 18, the priority at 22, the lists at 42 and 48.
    words(&[0, 6, 0]);
    words(&[1, 4]);
    words(&[20, 0, 20, 0, 0, 0, 26, 0, 0, 0]);
    words(&[2, 0, 3]);
    words(&[1, 1]);
    out
}

/// The lookup indices the priority table of [`jstf_lookups`] names in its offset field `field`.
fn jstf_list(table: &[u8], field: usize) -> Vec<u16> {
    let d = Data::new(JSTF, table);
    let at = 22 + usize::from(d.u16(22 + field).unwrap());
    (0..usize::from(d.u16(at).unwrap())).map(|i| d.u16(at + 2 + 2 * i).unwrap()).collect()
}

#[test]
fn justification_follows_lookups_put_before_the_substitutions() {
    let table = jstf_lookups();
    let moved = shift_jstf_gsub(&table, 2).unwrap();
    assert_eq!((jstf_list(&moved, 0), jstf_list(&moved, 12)), (vec![2, 5], vec![3]));
    assert_eq!(jstf_list(&moved, 4), [0, 3], "the GPOS lookups did not move");
    assert!(shift_jstf_gsub(&table, u16::MAX).is_err(), "an index past 65,535");
    for len in 0..table.len() {
        let _ = shift_jstf_gsub(&table[..len], 2);
    }
    for at in 0..table.len() {
        let mut bad = table.clone();
        bad[at] = 0xFF;
        let _ = shift_jstf_gsub(&bad, 2);
    }
}

#[test]
fn damaged_justification_tables_do_not_panic() {
    let table = jstf_table();
    let order = Order::new(vec![0, 3, 1, 5, 2, 4]);
    for len in 0..table.len() {
        let _ = jstf(&table[..len], &order);
    }
    for at in 0..table.len() {
        let mut bad = table.clone();
        bad[at] = 0xFF;
        let _ = jstf(&bad, &order);
    }
    assert!(jstf(&table, &Order::new(vec![0, 2, 1])).is_err(), "an extender past the glyph count");
    assert!(matches!(jstf(&vec![0; MAX_JSTF + 1], &order), Err(TablesError::TooLarge { .. })));
}
