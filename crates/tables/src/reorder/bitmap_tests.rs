//! `sbix` and the located bitmap tables in a new order, read back with read-fonts.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use read_fonts::tables::cblc::Cblc;
use read_fonts::tables::sbix::Sbix;
use read_fonts::types::GlyphId;
use read_fonts::{FontData, FontRead};

use super::super::be::put_u16;
use super::*;

const GLYPHS: usize = 6;

fn orders() -> [Order; 3] {
    [vec![0, 5, 4, 3, 2, 1], vec![0, 1, 4, 2, 5, 3], vec![0, 3, 1, 5, 2, 4]].map(Order::new)
}

fn identity() -> Order {
    Order::new((0..GLYPHS as u16).collect())
}

/// Two strikes of the same size and different resolutions; glyph 2 is a duplicate of 1 and, in
/// the second strike, glyph 4 a duplicate of 5.
fn sbix_table() -> Vec<u8> {
    let bitmap = |kind: &[u8; 4], data: &[u8]| [&[0, 1, 0, 2][..], kind, data].concat();
    let strikes: [(u16, [Vec<u8>; GLYPHS]); 2] = [
        (72, [vec![], bitmap(b"png ", b"one"), bitmap(b"dupe", &[0, 1]), vec![], bitmap(b"jpg ", b"four!"), vec![]]),
        (144, [vec![], bitmap(b"png ", b"ONE"), vec![], bitmap(b"tiff", b"three"), bitmap(b"dupe", &[0, 5]), bitmap(b"png ", b"FIVE")]),
    ];
    let mut out = vec![0, 1, 0, 1];
    put_u32(&mut out, 2);
    let mut at = 8 + 4 * 2;
    let mut bodies = Vec::new();
    for (ppi, glyphs) in &strikes {
        put_u32(&mut out, at as u32);
        let mut strike = Vec::new();
        put_u16(&mut strike, 20);
        put_u16(&mut strike, *ppi);
        let mut offset = 4 + 4 * (GLYPHS + 1);
        for g in glyphs {
            put_u32(&mut strike, offset as u32);
            offset += g.len();
        }
        put_u32(&mut strike, offset as u32);
        glyphs.iter().for_each(|g| strike.extend_from_slice(g));
        at += strike.len();
        bodies.extend(strike);
    }
    out.extend(bodies);
    out
}

/// The type and data of each glyph's bitmap.
type Bitmaps = Vec<Option<(String, Vec<u8>)>>;

/// Resolution, then type and data of each glyph's bitmap, by the original glyph ids; the data of
/// a duplicate is the original id of the glyph it names.
fn sbix_view(table: &[u8], order: &Order) -> Vec<(u16, Bitmaps)> {
    let sbix = Sbix::read(FontData::new(table), GLYPHS as u16).unwrap();
    sbix.strikes()
        .iter()
        .map(|strike| {
            let strike = strike.unwrap();
            let glyphs = order.old_to_new.iter().map(|new| {
                strike.glyph_data(GlyphId::from(*new)).unwrap().map(|g| {
                    let kind = g.graphic_type().to_string();
                    let data = if kind == "dupe" {
                        let named = u16::from_be_bytes([g.data()[0], g.data()[1]]);
                        order.new_to_old[usize::from(named)].to_be_bytes().to_vec()
                    } else {
                        g.data().to_vec()
                    };
                    (kind, data)
                })
            });
            (strike.ppi(), glyphs.collect())
        })
        .collect()
}

#[test]
fn sbix_strikes_keep_each_glyphs_bitmap() {
    let table = sbix_table();
    let before = sbix_view(&table, &identity());
    assert_eq!((before[0].0, before[1].0), (72, 144), "both strikes of one size stay");
    assert_eq!(before[1].1[4], Some(("dupe".into(), vec![0, 5])));
    for order in orders() {
        let out = sbix(&table, &order).unwrap();
        assert_ne!(out, table);
        assert_eq!(sbix_view(&out, &order), before, "{:?}", order.new_to_old);
        assert_eq!(sbix(&out, &order.inverse()).unwrap(), table, "the inverse order restores the table");
    }
}

#[test]
fn damaged_sbix_tables_are_refused() {
    let table = sbix_table();
    let order = &orders()[2];
    for len in 0..table.len() {
        assert!(sbix(&table[..len], order).is_err(), "{len} bytes");
    }
    let mut bad = table.clone();
    let named = table.windows(4).position(|w| w == b"dupe").unwrap() + 5;
    bad[named] = 6;
    assert!(sbix(&bad, order).is_err(), "a duplicate of a glyph past the glyph count");
    // One strike more than allowed, all different places in the same bytes.
    let mut many = vec![0, 1, 0, 1];
    put_u32(&mut many, 257);
    for i in 0..257 {
        put_u32(&mut many, i);
    }
    assert!(matches!(sbix(&many, order), Err(TablesError::TooLarge { .. })));
}

/// An index subtable: index format, image format, and its glyphs (all consecutive) with their
/// images. Format 2 needs images of one size.
type Subtable<'a> = (u16, u16, &'a [(u16, &'a [u8])]);

/// `CBLC` and `CBDT` of strikes over glyphs 1 to 5.
fn located_tables(strikes: &[&[Subtable<'_>]]) -> (Vec<u8>, Vec<u8>) {
    let mut data = vec![0, 3, 0, 0];
    let mut loc = vec![0, 3, 0, 0];
    put_u32(&mut loc, strikes.len() as u32);
    let mut arrays: Vec<u8> = Vec::new();
    for (s, subtables) in strikes.iter().enumerate() {
        let mut array = Vec::new();
        let mut bodies: Vec<u8> = Vec::new();
        for (index_format, image_format, glyphs) in *subtables {
            put_u16(&mut array, glyphs[0].0);
            put_u16(&mut array, glyphs[glyphs.len() - 1].0);
            put_u32(&mut array, (8 * subtables.len() + bodies.len()) as u32);
            put_u16(&mut bodies, *index_format);
            put_u16(&mut bodies, *image_format);
            put_u32(&mut bodies, data.len() as u32);
            let mut rel = 0usize;
            if *index_format == 2 {
                put_u32(&mut bodies, glyphs[0].1.len() as u32);
                bodies.extend_from_slice(&[9, 8, 1, 7, 10, 2, 6, 11]);
            } else {
                for (_, image) in *glyphs {
                    if *index_format == 1 {
                        put_u32(&mut bodies, rel as u32)
                    } else {
                        put_u16(&mut bodies, rel as u16)
                    }
                    rel += image.len();
                }
                if *index_format == 1 {
                    put_u32(&mut bodies, rel as u32)
                } else {
                    put_u16(&mut bodies, rel as u16)
                }
                if !bodies.len().is_multiple_of(4) {
                    put_u16(&mut bodies, 0);
                }
            }
            glyphs.iter().for_each(|(_, image)| data.extend_from_slice(image));
        }
        array.extend(bodies);
        put_u32(&mut loc, (8 + 48 * strikes.len() + arrays.len()) as u32);
        put_u32(&mut loc, array.len() as u32);
        put_u32(&mut loc, subtables.len() as u32);
        put_u32(&mut loc, 0);
        loc.extend_from_slice(&[0; 24]);
        put_u16(&mut loc, 1);
        put_u16(&mut loc, 5);
        loc.extend_from_slice(&[20 + s as u8, 20 + s as u8, 32, 1]);
        arrays.extend(array);
    }
    loc.extend(arrays);
    (loc, data)
}

/// The image format and image of each glyph.
type Images = Vec<Option<(u16, Vec<u8>)>>;

/// For each strike, the image format and image of each glyph, by the original glyph ids.
fn located_view(loc: &[u8], data: &[u8], order: &Order) -> Vec<Images> {
    let cblc = Cblc::read(FontData::new(loc)).unwrap();
    cblc.bitmap_sizes()
        .iter()
        .map(|size| {
            order
                .old_to_new
                .iter()
                .map(|new| {
                    let at = size.location(cblc.offset_data(), GlyphId::from(*new)).ok()?;
                    let image = data[at.data_offset..at.data_offset + at.data_size].to_vec();
                    (!image.is_empty()).then_some((at.format, image))
                })
                .collect()
        })
        .collect()
}

const STRIKES: [&[Subtable<'static>]; 2] = [
    &[(1, 17, &[(1, b"one"), (2, b"two2"), (3, b"three")]), (1, 18, &[(4, b"FOUR"), (5, b"FIVE5")])],
    &[(2, 19, &[(1, b"AAAA"), (2, b"BBBB"), (3, b"CCCC")]), (3, 17, &[(4, b"d"), (5, b"eee")])],
];

#[test]
fn located_bitmaps_follow_their_glyphs_when_subtables_interleave() {
    let (loc, data) = located_tables(&STRIKES);
    let before = located_view(&loc, &data, &identity());
    assert_eq!(before[0][5], Some((18, b"FIVE5".to_vec())));
    assert_eq!(before[1][3], Some((19, b"CCCC".to_vec())));
    for order in orders() {
        let (new_loc, new_data) = located(*b"CBLC", &loc, *b"CBDT", &data, &order).unwrap();
        assert_eq!(located_view(&new_loc, &new_data, &order), before, "{:?}", order.new_to_old);
        // No range holds a glyph of another one.
        let d = Data::new(*b"CBLC", &new_loc);
        for s in 0..STRIKES.len() {
            let (array, count) = (d.u32_usize(8 + 48 * s).unwrap(), d.u32_usize(16 + 48 * s).unwrap());
            let ranges: Vec<(u16, u16)> = (0..count).map(|i| (d.u16(array + 8 * i).unwrap(), d.u16(array + 8 * i + 2).unwrap())).collect();
            assert!(ranges.windows(2).all(|w| w[0].1 < w[1].0), "{ranges:?}");
        }
        let (back_loc, back_data) = located(*b"CBLC", &new_loc, *b"CBDT", &new_data, &order.inverse()).unwrap();
        assert_eq!(located_view(&back_loc, &back_data, &identity()), before);
    }
}

#[test]
fn an_order_that_keeps_ranges_whole_is_undone_by_its_inverse() {
    let (loc, data) = located_tables(&STRIKES);
    let reverse = &orders()[0];
    let (new_loc, new_data) = located(*b"CBLC", &loc, *b"CBDT", &data, reverse).unwrap();
    let back = located(*b"CBLC", &new_loc, *b"CBDT", &new_data, &reverse.inverse()).unwrap();
    assert_eq!(back, (loc, data));
}

#[test]
fn composite_bitmaps_name_the_same_components() {
    // Glyph 5 (image format 8) is glyphs 1 and 3 at two places.
    let composite: &[u8] = &[2, 8, 0, 2, 8, 0, 0, 2, 0, 1, 0, 0, 0, 3, 1, 4];
    let (loc, data) = located_tables(&[&[(1, 17, &[(1, b"one"), (2, b"two"), (3, b"three")]), (1, 8, &[(5, composite)])]]);
    let order = Order::new(vec![0, 5, 4, 3, 2, 1]);
    let (new_loc, new_data) = located(*b"EBLC", &loc, *b"EBDT", &data, &order).unwrap();
    let view = located_view(&new_loc, &new_data, &order);
    assert_eq!(view[0][5], Some((8, vec![2, 8, 0, 2, 8, 0, 0, 2, 0, 5, 0, 0, 0, 3, 1, 4])));
}

#[test]
fn a_glyph_in_two_index_subtables_keeps_the_bitmap_of_the_first() {
    let (loc, data) = located_tables(&[&[(1, 17, &[(3, b"three"), (4, b"four")]), (1, 18, &[(2, b"TWO"), (3, b"THREE")])]]);
    let order = Order::new(vec![0, 5, 4, 3, 2, 1]);
    let (new_loc, new_data) = located(*b"CBLC", &loc, *b"CBDT", &data, &order).unwrap();
    let view = located_view(&new_loc, &new_data, &order);
    assert_eq!(view[0], [None, None, Some((18, b"TWO".to_vec())), Some((17, b"three".to_vec())), Some((17, b"four".to_vec())), None]);
}
