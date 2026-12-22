//! Every `kern` format in a new order, its kerning read back with read-fonts.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use read_fonts::tables::kern::{Kern, SubtableKind};
use read_fonts::types::GlyphId;
use read_fonts::{FontData, FontRead};

use super::*;

const GLYPHS: u16 = 6;

fn words(values: &[u16]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_be_bytes()).collect()
}

/// An OpenType table of subtables given as (format, body after the six-byte header).
fn opentype(subtables: &[(u8, Vec<u8>)]) -> Vec<u8> {
    let mut out = words(&[0, subtables.len() as u16]);
    for (format, body) in subtables {
        out.extend(words(&[0, 6 + body.len() as u16]));
        out.extend([*format, 1]);
        out.extend(body);
    }
    out
}

/// An Apple table of subtables given as (format, body after the eight-byte header).
fn apple(subtables: &[(u8, Vec<u8>)]) -> Vec<u8> {
    let mut out = words(&[1, 0, 0, subtables.len() as u16]);
    for (format, body) in subtables {
        out.extend((8 + body.len() as u32).to_be_bytes());
        out.extend([0, *format, 0, 0]);
        out.extend(body);
    }
    out
}

/// Format 0: 1 3 → -10, 3 1 → -20, 5 5 → 30.
fn pair_list() -> Vec<u8> {
    words(&[3, 12, 1, 6, 1, 3, -10i16 as u16, 3, 1, -20i16 as u16, 5, 5, 30])
}

/// Format 2 behind a header of `header` bytes: glyphs 2 and 3 are the left classes 1 and 2,
/// glyphs 3 to 5 the right classes 1, 0 and 1; class 0 does not kern.
fn class_array(header: u16) -> Vec<u8> {
    let (left, right) = (header + 8, header + 8 + 8);
    let array = right + 10;
    let mut out = words(&[4, left, right, array]);
    out.extend(words(&[2, 2, array + 4, array + 8]));
    out.extend(words(&[3, 3, 2, 0, 2]));
    out.extend(words(&[0, 0, 0, -40i16 as u16, 0, 50]));
    out
}

/// Format 3: a class per glyph on both sides; left class 1 (glyphs 1 and 4) before right class
/// 1 (glyph 2) is -60.
fn class_bytes(glyphs: u16) -> Vec<u8> {
    let mut out = words(&[glyphs]);
    out.extend([2, 2, 2, 0]);
    out.extend(words(&[0, -60i16 as u16]));
    out.extend((0..glyphs).map(|g| u8::from(matches!(g, 1 | 4))));
    out.extend((0..glyphs).map(|g| u8::from(g == 2)));
    out.extend([0, 0, 0, 1]);
    out
}

/// The kerning of every pair in every subtable, by the glyph ids of the original order.
fn kerning(table: &[u8], order: &Order) -> Vec<(usize, u16, u16, i32)> {
    let kern = Kern::read(FontData::new(table)).unwrap();
    let mut out = Vec::new();
    for (i, sub) in kern.subtables().enumerate() {
        let kind = sub.unwrap().kind().unwrap();
        for left in 0..GLYPHS {
            for right in 0..GLYPHS {
                let (l, r) = (GlyphId::from(order.old_to_new[usize::from(left)]), GlyphId::from(order.old_to_new[usize::from(right)]));
                let value = match &kind {
                    SubtableKind::Format0(t) => t.kerning(l, r),
                    SubtableKind::Format2(t) => t.kerning(l, r),
                    SubtableKind::Format3(t) => t.kerning(l, r),
                    _ => panic!("a state table"),
                };
                if let Some(value @ (..=-1 | 1..)) = value {
                    out.push((i, left, right, value));
                }
            }
        }
    }
    out
}

fn identity() -> Order {
    Order::new((0..GLYPHS).collect())
}

fn orders() -> [Order; 3] {
    [vec![0, 5, 4, 3, 2, 1], vec![0, 2, 1, 4, 5, 3], vec![0, 3, 1, 5, 2, 4]].map(Order::new)
}

#[test]
fn every_pair_keeps_its_kerning_in_any_order() {
    let pairs = [(1, 3, -10), (3, 1, -20), (5, 5, 30)];
    let classes = [(2, 3, -40), (2, 5, -40), (3, 3, 50), (3, 5, 50)];
    let bytes = [(1, 2, -60), (4, 2, -60)];
    let expected = |tables: &[&[(u16, u16, i32)]]| -> Vec<(usize, u16, u16, i32)> {
        tables.iter().enumerate().flat_map(|(i, t)| t.iter().map(move |(l, r, v)| (i, *l, *r, *v))).collect()
    };
    let cases = [
        (opentype(&[(0, pair_list()), (2, class_array(6))]), expected(&[&pairs, &classes])),
        (opentype(&[(2, class_array(6)), (0, pair_list())]), expected(&[&classes, &pairs])),
        (apple(&[(2, class_array(8)), (0, pair_list()), (3, class_bytes(GLYPHS))]), expected(&[&classes, &pairs, &bytes])),
    ];
    for (table, wanted) in cases {
        assert_eq!(kerning(&table, &identity()), wanted, "the fixture");
        for order in orders() {
            let out = kern(&table, &order).unwrap();
            assert_ne!(out, table);
            assert_eq!(kerning(&out, &order), wanted, "{:?}", order.new_to_old);
            let back = kern(&out, &order.inverse()).unwrap();
            assert_eq!(kerning(&back, &identity()), wanted);
        }
    }
}

/// The stored length of a subtable with padding after its pairs places the next one; a length past the table, or one
/// that wrapped, does not.
#[test]
fn padding_after_the_pairs_belongs_to_their_subtable() {
    let mut padded = pair_list();
    padded.extend([0; 4]);
    let table = opentype(&[(0, padded), (2, class_array(6))]);
    let wanted = kerning(&table, &identity());
    assert_eq!(wanted.len(), 7, "the fixture");
    for order in orders() {
        let out = kern(&table, &order).unwrap();
        assert_eq!(kerning(&out, &order), wanted, "{:?}", order.new_to_old);
    }
    let length = kern_pairs_length;
    assert_eq!([length(100, 4, 36, 3), length(100, 4, 32, 3), length(30, 4, 36, 3)], [36, 32, 32]);
    assert_eq!(length(70_000, 4, 16, 10_923), 65_552, "65,552 is stored as 16");
}

#[test]
fn an_order_that_keeps_class_ranges_whole_is_undone_by_its_inverse() {
    let table = apple(&[(0, pair_list()), (2, class_array(8)), (3, class_bytes(GLYPHS))]);
    let reverse = &orders()[0];
    let there = kern(&table, reverse).unwrap();
    assert_eq!(there.len(), table.len());
    assert_eq!(kern(&there, &reverse.inverse()).unwrap(), table);
}

#[test]
fn a_state_table_gets_a_class_table_for_the_new_ids() {
    // State size 4, class table at 10, the other tables at 16; glyphs 2 to 3 have the classes
    // 4 and 5. Glyphs outside the class table have class 1.
    let mut body = words(&[4, 10, 16, 16, 16, 2, 2]);
    body.extend([4, 5]);
    body.extend([0xAA; 8]);
    let table = apple(&[(1, body)]);
    let class = |table: &[u8], g: u16| -> u8 {
        let d = Data::new(*b"kern", table);
        let at = 16 + usize::from(d.u16(18).unwrap());
        let (first, count) = (d.u16(at).unwrap(), d.u16(at + 2).unwrap());
        g.checked_sub(first).filter(|i| *i < count).map_or(1, |i| d.u8(at + 4 + usize::from(i)).unwrap())
    };
    // Glyph 3 becomes 1 and glyph 2 becomes 4, with two unlisted glyphs between them.
    let order = Order::new(vec![0, 3, 1, 5, 2, 4]);
    let out = kern(&table, &order).unwrap();
    let classes: Vec<u8> = (0..GLYPHS).map(|g| class(&out, g)).collect();
    assert_eq!(classes, [1, 5, 1, 1, 4, 1]);
    assert_eq!(out[16 + 16..16 + 24], [0xAA; 8], "the states stay in place");
    let d = Data::new(*b"kern", &out);
    assert_eq!(d.u32_usize(8).unwrap(), out.len() - 8, "the subtable length follows");
}

#[test]
fn unknown_and_damaged_subtables_are_refused() {
    let order = &orders()[2];
    for table in [opentype(&[(1, vec![0; 20])]), opentype(&[(3, class_bytes(GLYPHS))]), apple(&[(4, vec![0; 20])]), words(&[2, 0])] {
        assert!(matches!(kern(&table, order), Err(TablesError::Unsupported(_))));
    }
    // Format 3 for the first three glyphs, when others move there.
    let partial = apple(&[(3, class_bytes(3))]);
    assert!(matches!(kern(&partial, order), Err(TablesError::Unsupported(_))));
    assert!(kern(&partial, &Order::new(vec![0, 2, 1, 3, 5, 4])).is_ok(), "the three keep to themselves");
    let table = apple(&[(2, class_array(8)), (3, class_bytes(GLYPHS)), (0, pair_list())]);
    for len in 0..table.len() {
        assert!(kern(&table[..len], order).is_err(), "{len} bytes");
    }
    for at in 0..table.len() {
        let mut bad = table.clone();
        bad[at] = 0xFF;
        let _ = kern(&bad, order);
    }
}
