//! The Apple layout tables on fonts built here: what the fixtures of `fixtures_tests` leave
//! out (every lookup format, shared and missing records, kept glyph ids, mirrored brackets,
//! ties, damaged tables) and the tables that can only be copied.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use super::super::{SubsetOptions, SubsetResult, subset};
use super::*;
use crate::sfnt::Flavour;

fn words(values: &[u16]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_be_bytes()).collect()
}

/// A font of `n` glyphs that holds `maxp` and `table` only.
fn font(n: u16, tag: Tag, table: Vec<u8>) -> SfntFont {
    let mut font = SfntFont::new(Flavour::TrueType);
    font.insert(*b"maxp", words(&[0, 0x5000, n]));
    font.insert(tag, table);
    font
}

fn keep(font: &SfntFont, gids: &[u32]) -> SubsetResult {
    subset(font, &SubsetOptions { gids: gids.to_vec(), ..SubsetOptions::default() }).unwrap()
}

/// The value the lookup at `at` gives each of the `n` glyphs of an output table.
fn values(table: &[u8], at: usize, n: usize) -> Vec<Option<u16>> {
    let mut out = vec![None; n];
    for (g, v) in aat_lookup(table, at, n, &mut Budget::default()).unwrap() {
        out[g as usize] = Some(v);
    }
    out
}

fn u16_at(table: &[u8], at: usize) -> u16 {
    u16::from_be_bytes([table[at], table[at + 1]])
}

/// The words of the record each glyph of an `lcar` or `opbd` table points at; empty for a null
/// offset, `None` for a glyph the lookup leaves out.
fn records(table: &[u8], n: usize, len: impl Fn(usize) -> usize) -> Vec<Option<Vec<u16>>> {
    let record = |at: usize| if at == 0 { Vec::new() } else { (0..len(at)).map(|i| u16_at(table, at + 2 * i)).collect() };
    values(table, 6, n).into_iter().map(|v| v.map(|at| record(usize::from(at)))).collect()
}

/// The five lookup formats giving glyphs 1, 2 and 3 of 5 the values `a`, `a` and `b`; format 0
/// gives the others `rest`.
fn lookups(a: u16, b: u16, rest: u16) -> [Vec<u8>; 5] {
    [
        words(&[0, rest, a, a, b, rest]),
        words(&[2, 6, 2, 12, 1, 0, 2, 1, a, 3, 3, b, 0xFFFF, 0xFFFF, 0]),
        words(&[4, 6, 1, 6, 0, 0, 3, 1, 24, 0xFFFF, 0xFFFF, 0, a, a, b]),
        words(&[6, 4, 3, 8, 1, 4, 1, a, 2, a, 3, b, 0xFFFF, 0]),
        words(&[8, 1, 3, a, a, b]),
    ]
}

#[test]
fn records_are_kept_from_every_lookup_format() {
    for i in 0..5 {
        // Two records after room for the longest lookup: one caret, then two.
        let (one, two) = (46u16, 50u16);
        let mut table = words(&[1, 0, 0]);
        table.extend(&lookups(one, two, 0)[i]);
        table.resize(46, 0);
        table.extend(words(&[1, 111, 2, 222, 333]));
        let r = keep(&font(5, *b"lcar", table), &[2, 3]);
        let out = r.font.get(*b"lcar").unwrap();
        let carets = |at: usize| 1 + usize::from(u16_at(out, at));
        let mut found = records(out, 3, carets);
        // Format 0 names every glyph, `.notdef` with a null offset.
        assert_eq!(found.remove(0), (i == 0).then(Vec::new), "format {i}");
        assert_eq!(found, [Some(vec![1, 111]), Some(vec![2, 222, 333])], "format {i}");
    }
}

#[test]
fn glyphs_that_share_a_record_still_share_it() {
    // opbd: glyphs 1 and 2 share the record at 46, glyph 3 has an equal one, glyph 4 another.
    let mut table = words(&[1, 0, 0, 0, 0, 46, 46, 54, 62]);
    table.resize(46, 0);
    for r in [[1, 2, 3, 4], [1, 2, 3, 4], [5, 6, 7, 8]] {
        table.extend(words(&r));
    }
    let input = font(5, *b"opbd", table);
    let r = keep(&input, &[1, 2, 3, 4]);
    let out = r.font.get(*b"opbd").unwrap();
    let same = Some(vec![1, 2, 3, 4]);
    assert_eq!(records(out, 5, |_| 4), [Some(vec![]), same.clone(), same.clone(), same.clone(), Some(vec![5, 6, 7, 8])]);
    let at = values(out, 6, 5);
    assert_eq!((at[1], at[2]), (at[2], at[3]));
    assert_eq!(out.len(), usize::from(at[4].unwrap()) + 8, "two records after the lookup");

    // With the glyph ids kept, the emptied glyphs 1 to 3 have no record.
    let options = SubsetOptions { gids: vec![4], retain_gids: true, ..SubsetOptions::default() };
    let r = subset(&input, &options).unwrap();
    assert_eq!(records(r.font.get(*b"opbd").unwrap(), 5, |_| 4), [Some(vec![]), None, None, None, Some(vec![5, 6, 7, 8])]);
}

#[test]
fn anchor_points_follow_their_glyphs() {
    // Flags 7, the lookup at 12, the data at 24: glyph 1 has two points, glyph 2 one.
    let mut table = words(&[0, 7, 0, 12, 0, 24, 8, 1, 2, 0, 12, 0]);
    table.extend(words(&[0, 2, 10, 20, 30, 40, 0, 1, 50, 60]));
    let input = font(4, *b"ankr", table);
    let r = keep(&input, &[2]);
    let out = r.font.get(*b"ankr").unwrap();
    let d = Data::new(*b"ankr", out);
    assert_eq!((d.u32(0).unwrap(), d.u32(4).unwrap()), (7, 12));
    let data = d.u32_usize(8).unwrap();
    assert_eq!((data % 4, values(out, 12, 2)), (0, vec![None, Some(0)]));
    assert_eq!(out[data..], words(&[0, 1, 50, 60]));
    assert!(keep(&input, &[3]).font.get(*b"ankr").is_none(), "glyph 3 has no anchors");
}

/// `bsln` format 1 or 3 whose 32 deltas or control points are 100, 101…
fn bsln(format: u16, default: u16, standard: Option<u16>, lookup: &[u8]) -> Vec<u8> {
    let mut table = words(&[1, 0, format, default]);
    table.extend(standard.map(u16::to_be_bytes).into_iter().flatten());
    table.extend(words(&(100..132).collect::<Vec<u16>>()));
    table.extend(lookup);
    table
}

#[test]
fn baselines_take_the_default_most_kept_glyphs_use() {
    // Glyphs 1 and 2 hang (3), glyph 3 is centered (1), the others use the default 0.
    let input = font(5, *b"bsln", bsln(1, 0, None, &lookups(3, 1, 0)[3]));
    let table = |gids: &[u32]| keep(&input, gids).font.get(*b"bsln").unwrap().to_vec();
    let out = table(&[1, 2, 3]);
    assert_eq!((u16_at(&out, 4), u16_at(&out, 6)), (1, 3));
    assert_eq!(values(&out, 72, 4), [Some(0), None, None, Some(1)]);
    assert_eq!(out[8..72], bsln(1, 0, None, &[])[8..]);
    // A tie keeps the input's default when it is one of the values.
    assert_eq!(u16_at(&table(&[1]), 6), 0);
    // Only the default: no lookup.
    assert_eq!(table(&[4]), bsln(0, 0, None, &[]));

    // Format 3 measures the baselines on glyph 4, which joins the subset and is renumbered.
    let r = keep(&font(5, *b"bsln", bsln(3, 1, Some(4), &lookups(0, 1, 1)[3])), &[1]);
    assert_eq!(r.glyph_map.keys().copied().collect::<Vec<_>>(), [0, 1, 4]);
    let out = r.font.get(*b"bsln").unwrap();
    assert_eq!((u16_at(out, 4), u16_at(out, 6), u16_at(out, 8)), (3, 1, 2));
    assert_eq!(values(out, 74, 3), [None, Some(0), None]);
}

#[test]
fn a_mirrored_bracket_keeps_the_distance_to_its_partner() {
    // Glyphs 1 and 4 mirror each other across glyphs 2 and 3; 0xB is the class of a neutral.
    let table = words(&[3, 0, 1, 0, 8, 1, 4, 0x130B, 0x000B, 0, 0x1D0B]);
    let input = font(6, *b"prop", table);
    let properties = |gids: &[u32], retain: bool| {
        let r = subset(&input, &SubsetOptions { gids: gids.to_vec(), retain_gids: retain, ..SubsetOptions::default() }).unwrap();
        let table = r.font.get(*b"prop").unwrap().to_vec();
        let default = u16_at(&table, 6);
        let n = r.glyph_map.len();
        let listed = if u16_at(&table, 4) == 1 { values(&table, 8, n) } else { vec![None; n] };
        listed.into_iter().map(|v| v.unwrap_or(default)).collect::<Vec<_>>()
    };
    assert_eq!(properties(&[1, 2, 3, 4], false), [0, 0x130B, 0x000B, 0, 0x1D0B], "3 apart as before");
    assert_eq!(properties(&[1, 4], false), [0, 0x110B, 0x1F0B], "now neighbours");
    assert_eq!(properties(&[1, 4], true)[1], 0x130B, "glyph ids kept: 3 apart");
    assert_eq!(properties(&[1], false), [0, 0x000B], "no partner to swap with");
}

#[test]
fn damaged_apple_tables_are_errors_not_crashes() {
    let refused = |tag: &Tag, table: Vec<u8>| {
        let e = subset(&font(5, *tag, table), &SubsetOptions { gids: vec![1, 2, 3], ..SubsetOptions::default() }).unwrap_err().to_string();
        assert!(e.contains(crate::sfnt::tag_str(*tag).trim()), "{e}");
    };
    // Unknown formats, unknown lookup formats, and every length short of a whole table.
    let whole: [(&Tag, Vec<u8>, usize); 4] = [
        (b"bsln", bsln(3, 0, Some(4), &lookups(3, 1, 0)[4]), 4),
        (b"lcar", [words(&[1, 0, 0]), lookups(18, 18, 0)[4].clone(), words(&[1, 5])].concat(), 4),
        (b"opbd", [words(&[1, 0, 0]), lookups(18, 18, 0)[4].clone(), words(&[1, 2, 3, 4])].concat(), 4),
        (b"ankr", [words(&[0, 0, 0, 12, 0, 24]), lookups(0, 0, 0)[4].clone(), words(&[0, 1, 5, 6])].concat(), 0),
    ];
    for (tag, table, format_at) in whole {
        assert!(subset(&font(5, *tag, table.clone()), &SubsetOptions { gids: vec![1, 2, 3], ..SubsetOptions::default() }).is_ok());
        let mut unknown = table.clone();
        unknown[format_at + 1] = 9;
        refused(tag, unknown);
        for len in 0..table.len() {
            // A number array that ends early gives fewer glyphs values, so some cuts still read.
            let _ = subset(&font(5, *tag, table[..len].to_vec()), &SubsetOptions { gids: vec![1, 2, 3], ..SubsetOptions::default() });
        }
        refused(tag, table[..5].to_vec());
    }
    refused(b"prop", words(&[3, 0, 2, 0]));
    refused(b"prop", words(&[3, 0, 1, 0, 5]));
    // The baselines measured on a glyph the font does not have.
    refused(b"bsln", bsln(2, 0, Some(5), &[]));
}

#[test]
fn overlapping_anchor_lists_are_refused_quickly() {
    // Each glyph's list starts one byte after the last glyph's, and each claims 16.8 million
    // points, all of the same byte: equal records of 67 MB each.
    let glyphs = 60_000u16;
    let mut table = words(&[0, 0, 0, 12]);
    let data = 12 + 6 + 2 * u32::from(glyphs);
    table.extend(data.to_be_bytes());
    table.extend(words(&[8, 0, glyphs]));
    table.extend((0..glyphs).flat_map(u16::to_be_bytes));
    table.resize(data as usize + 80_000_000, 1);
    let input = font(glyphs, *b"ankr", table);
    let started = std::time::Instant::now();
    assert!(subset(&input, &SubsetOptions { all_glyphs: true, ..SubsetOptions::default() }).is_err());
    assert!(started.elapsed().as_secs() < 10, "took {:?}", started.elapsed());
}

#[test]
fn tables_that_name_glyphs_are_copied_only_with_every_glyph() {
    let mut input = font(3, *b"morx", vec![1, 2, 3, 4]);
    input.insert(*b"zzzz", vec![5, 6]);
    input.insert(*b"Silf", vec![7]);
    let ask = |gids: &[u32], listed: bool, retain: bool| {
        let mut o = SubsetOptions { gids: gids.to_vec(), passthrough_tables: !listed, retain_gids: retain, ..SubsetOptions::default() };
        o.drop_tables.clear();
        if listed {
            o.no_subset_tables.extend([*b"morx", *b"zzzz", *b"Silf"]);
        }
        subset(&input, &o).unwrap()
    };
    for listed in [false, true] {
        // Glyph 2 goes, with the glyph ids kept or not.
        for retain in [false, true] {
            let r = ask(&[1], listed, retain);
            assert_eq!(r.font.get(*b"zzzz"), Some(&[5u8, 6][..]));
            for tag in [*b"morx", *b"Silf"] {
                assert!(r.font.get(tag).is_none());
                let reason = &r.dropped.iter().find(|d| d.tag == tag).unwrap().reason;
                assert!(reason.contains("by number"), "{reason}");
            }
        }
        // Every glyph stays, or keeps its place.
        for gids in [&[1, 2][..], &[2]] {
            let r = ask(gids, listed, gids.len() == 1);
            assert_eq!((r.font.get(*b"morx"), r.font.get(*b"Silf")), (Some(&[1u8, 2, 3, 4][..]), Some(&[7u8][..])));
        }
    }
}

#[test]
fn jstf_is_copied_only_with_every_lookup() {
    // GPOS with `kern` and `zero` calling a lookup each: only `kern` is a default feature.
    let gpos = words(&[
        1, 0, 10, 32, 58, // header
        1, 0x4446, 0x4C54, 8, 4, 0, 0, 0xFFFF, 2, 0, 1, // DFLT with both features
        2, 0x6B65, 0x726E, 14, 0x7A65, 0x726F, 20, 0, 1, 0, 0, 1, 1, // kern: 0, zero: 1
        2, 6, 14, 1, 0, 1, 16, 1, 0, 1, 8, // two lookups with the same subtable
        1, 8, 4, 10, 1, 1, 1, // glyph 1 moves 10
    ]);
    let mut input = font(2, *b"GPOS", gpos);
    input.insert(*b"JSTF", vec![1, 2]);
    let ask = |features: Option<Vec<String>>| {
        let mut o = SubsetOptions { all_glyphs: true, passthrough_tables: true, layout_features: features, ..SubsetOptions::default() };
        o.drop_tables.clear();
        subset(&input, &o).unwrap()
    };
    assert_eq!(ask(Some(vec!["*".into()])).font.get(*b"JSTF"), Some(&[1u8, 2][..]));
    let r = ask(None);
    assert!(r.font.get(*b"JSTF").is_none(), "lookup 1 is gone");
    assert!(r.dropped.iter().any(|d| d.tag == *b"JSTF" && d.reason.contains("by number")), "{:?}", r.dropped);
}
