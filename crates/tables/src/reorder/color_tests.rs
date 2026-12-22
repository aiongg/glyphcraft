//! `COLR` and `VARC` in a new order, read back with read-fonts.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use read_fonts::tables::colr::{ClipBox, Colr as ReadColr, Paint};
use read_fonts::types::GlyphId;
use read_fonts::{FontData, FontRead};

use super::*;
use crate::sfnt::{Flavour, SfntFont};
use crate::subset::varc::tests::{component, describe, index2, table as varc_table};

const GLYPHS: u16 = 6;

fn be16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_be_bytes());
}

fn be32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_be_bytes());
}

/// Version 0: glyph 4 is glyphs 5 and 3, glyph 5 is glyph 3. Version 1: glyph 1 is a layer list
/// of glyph 3 in palette entry 7 and glyph 4 in entry 8, glyph 2 draws color glyph 1. Glyphs 1
/// and 2 share one clip box, glyph 5 has another with a variation index.
fn colr_table() -> Vec<u8> {
    let mut t = Vec::new();
    be16(&mut t, 1);
    be16(&mut t, 2);
    be32(&mut t, 34);
    be32(&mut t, 46);
    be16(&mut t, 3);
    for at in [58, 74, 117, 0, 0] {
        be32(&mut t, at);
    }
    for v in [4, 0, 2, 5, 2, 1] {
        be16(&mut t, v);
    }
    for v in [5, 0, 3, 1, 3, 2] {
        be16(&mut t, v);
    }
    assert_eq!(t.len(), 58);
    be32(&mut t, 2);
    for (g, paint) in [(1, 86), (2, 92)] {
        be16(&mut t, g);
        be32(&mut t, paint - 58);
    }
    assert_eq!(t.len(), 74);
    be32(&mut t, 2);
    be32(&mut t, 95 - 74);
    be32(&mut t, 106 - 74);
    assert_eq!(t.len(), 86);
    t.extend_from_slice(&[1, 2, 0, 0, 0, 0]);
    t.extend_from_slice(&[11, 0, 1]);
    for (g, entry) in [(3u8, 7u8), (4, 8)] {
        t.extend_from_slice(&[10, 0, 0, 6, 0, g, 2, 0, entry, 0x40, 0]);
    }
    assert_eq!(t.len(), 117);
    t.push(1);
    be32(&mut t, 2);
    t.extend_from_slice(&[0, 1, 0, 2, 0, 0, 19, 0, 5, 0, 5, 0, 0, 28]);
    t.push(1);
    for v in [10, 20, 30, 40] {
        be16(&mut t, v);
    }
    t.push(2);
    for v in [50, 60, 70, 80] {
        be16(&mut t, v);
    }
    be32(&mut t, 0x0001_0002);
    t
}

fn paint(colr: &ReadColr<'_>, p: &Paint<'_>, name: &dyn Fn(u16) -> u16) -> String {
    match p {
        Paint::ColrLayers(p) => {
            let first = p.first_layer_index() as usize;
            let layers: Vec<String> = (first..first + usize::from(p.num_layers())).map(|i| paint(colr, &colr.v1_layer(i).unwrap().0, name)).collect();
            format!("[{}]", layers.join(", "))
        }
        Paint::ColrGlyph(p) => format!("color {}", name(p.glyph_id().to_u16())),
        Paint::Glyph(p) => format!("{} in {}", name(p.glyph_id().to_u16()), paint(colr, &p.paint().unwrap(), name)),
        Paint::Solid(p) => format!("entry {}", p.palette_index()),
        _ => panic!("another paint"),
    }
}

/// What each glyph draws, by the glyph ids of the original order.
fn view(table: &[u8], order: &Order) -> Vec<String> {
    let colr = ReadColr::read(FontData::new(table)).unwrap();
    let name = |new: u16| order.new_to_old[usize::from(new)];
    (0..usize::from(GLYPHS))
        .map(|old| {
            let g = GlyphId::from(order.old_to_new[old]);
            let mut out = String::new();
            if let Some(layers) = colr.v0_base_glyph(g) {
                for i in layers {
                    let (glyph, entry) = colr.v0_layer(i).unwrap();
                    out += &format!("{}/{entry} ", name(glyph.to_u16()));
                }
            }
            if let Some((p, _)) = colr.v1_base_glyph(g) {
                out += &paint(&colr, &p, &name);
            }
            match colr.v1_clip_box(g) {
                Some(ClipBox::Format1(b)) => out += &format!(" clip {} {}", b.x_min().to_i16(), b.y_max().to_i16()),
                Some(ClipBox::Format2(b)) => out += &format!(" clip {} {} var {:x}", b.x_min().to_i16(), b.y_max().to_i16(), b.var_index_base()),
                None => {}
            }
            out
        })
        .collect()
}

fn identity() -> Order {
    Order::new((0..GLYPHS).collect())
}

#[test]
fn color_glyphs_draw_the_same_in_any_order() {
    let table = colr_table();
    let before = view(&table, &identity());
    assert_eq!(before, ["", "[3 in entry 7, 4 in entry 8] clip 10 40", "color 1 clip 10 40", "", "5/0 3/1 ", "3/2  clip 50 80 var 10002"]);
    // The reverse; one that parts glyphs 1 and 2, which share a clip record; one that moves all.
    for new_to_old in [vec![0, 5, 4, 3, 2, 1], vec![0, 1, 3, 2, 4, 5], vec![0, 3, 1, 5, 2, 4]] {
        let order = Order::new(new_to_old.clone());
        let out = colr(&table, &order).unwrap();
        assert_ne!(out, table);
        assert_eq!(view(&out, &order), before, "{new_to_old:?}");
    }
}

#[test]
fn an_order_and_its_inverse_give_the_color_table_back() {
    let table = colr_table();
    let reverse = Order::new(vec![0, 5, 4, 3, 2, 1]);
    let there = colr(&table, &reverse).unwrap();
    assert_eq!(there.len(), table.len());
    assert_eq!(colr(&there, &reverse.inverse()).unwrap(), table);

    // The clip list ends the table, so one with more records replaces it and the way back does
    // the same.
    let split = Order::new(vec![0, 1, 3, 2, 4, 5]);
    let there = colr(&table, &split).unwrap();
    assert_eq!(there.len(), table.len() + 7, "one more clip record, the boxes shared");
    assert_eq!(colr(&there, &split.inverse()).unwrap(), table);

    // Followed by other data it stays, and the new list goes to the end.
    let mut longer = table.clone();
    longer.extend_from_slice(b"store");
    let out = colr(&longer, &split).unwrap();
    assert!(out.len() > longer.len());
    assert_eq!(out[117..longer.len()], longer[117..]);
    assert_eq!(view(&out, &split), view(&table, &identity()));
}

#[test]
fn damaged_color_tables_do_not_panic() {
    let table = colr_table();
    let order = Order::new(vec![0, 3, 1, 5, 2, 4]);
    for len in 0..table.len() {
        assert!(colr(&table[..len], &order).is_err(), "{len} bytes");
    }
    for at in 0..table.len() {
        let mut bad = table.clone();
        bad[at] = 0xFF;
        let _ = colr(&bad, &order);
    }
    // A layer glyph past the glyph count.
    let mut bad = table.clone();
    bad[47] = 6;
    assert!(colr(&bad, &order).is_err());
}

#[test]
fn variable_components_name_the_same_glyphs() {
    // Glyph 1 is made of 3 and 5, glyph 4 of 1.
    let records = vec![
        [component(3, None, None, None, None, Some((10, 20))), component(5, None, None, None, None, Some((-5, 0)))].concat(),
        component(1, None, None, None, None, Some((7, 8))),
    ];
    let table = varc_table(&[1, 4], None, None, None, index2(&records));
    let described = |bytes: Vec<u8>| {
        let mut font = SfntFont::new(Flavour::TrueType);
        font.insert(*b"VARC", bytes);
        describe(&font).unwrap()
    };
    let order = Order::new(vec![0, 5, 4, 3, 2, 1]);
    let there = varc(&table, &order).unwrap();
    let d = described(there.clone());
    assert_eq!(d.coverage, [2, 5], "glyph 4 comes first now");
    let parts: Vec<Vec<(u32, f32)>> = d.records.iter().map(|r| r.iter().map(|c| (c.gid, c.translate.0)).collect()).collect();
    assert_eq!(parts, [vec![(5, 7.0)], vec![(3, 10.0), (1, -5.0)]]);
    let back = varc(&there, &order.inverse()).unwrap();
    assert_eq!(described(back.clone()), described(table));
    assert_eq!(varc(&varc(&back, &order).unwrap(), &order.inverse()).unwrap(), back);

    let missing = varc_table(&[1], None, None, None, index2(&[component(6, None, None, None, None, None)]));
    assert!(varc(&missing, &order).is_err(), "a component past the glyph count");
}
