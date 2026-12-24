#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_compile::{Options, compile_ttf};
use glyphcraft_model::{Font, Path, Shape};

use super::*;
use crate::sfnt::read;

/// A font with outlines in A and V and an A–V kerning pair, so it has a `GPOS`.
fn kerned() -> SfntFont {
    let mut f = Font::new("Show Sans");
    for name in ["A", "V"] {
        f.glyph_mut(name).unwrap().layers[0].shapes.push(Shape::Path(Path::rect(50.0, 0.0, 550.0, 700.0)));
        f.glyph_mut(name).unwrap().layers[0].width = 600.0;
    }
    Arc::make_mut(&mut f.kerning).ltr.set("m01", "A", "V", -50.0);
    read(&compile_ttf(&f, &Options::default()).unwrap().bytes, 0).unwrap()
}

fn child<'a>(node: &'a ShowNode, name: &str) -> &'a ShowNode {
    node.children.iter().find(|c| c.name == name).unwrap_or_else(|| panic!("no `{name}` under `{}`", node.name))
}

#[test]
fn tables_show_decodes_head_cmap_and_gpos_with_glyph_names() {
    let font = kerned();
    let options = ShowOptions { tables: vec![*b"head", *b"cmap", *b"GPOS"], depth: None, glyph_names: true };
    let shown = show(&font, &options).unwrap();
    assert_eq!(shown.iter().map(|t| t.tag).collect::<Vec<_>>(), vec![*b"head", *b"cmap", *b"GPOS"]);
    assert!(shown.iter().all(|t| t.decoded && !t.truncated && t.error.is_none()));

    let head = &shown[0].root;
    assert_eq!(child(head, "unitsPerEm").value.as_deref(), Some("1000"));
    assert_eq!(child(head, "magicNumber").value.as_deref(), Some("0x5F0F3CF5"));
    assert_eq!(child(head, "unitsPerEm").kind, "uint16");

    let cmap = &shown[1].root;
    let records = child(cmap, "encodingRecords");
    let mapped_a = records.children.iter().any(|r| {
        let mappings = child(child(r, "subtable"), "mappings");
        mappings.children.iter().any(|m| m.name == "U+0041" && m.value.as_deref().is_some_and(|v| v.starts_with("A (")))
    });
    assert!(mapped_a, "U+0041 maps to A, by name");

    let pair = find(&shown, "GPOS.lookupList.lookups[0]").unwrap();
    assert!(child(pair, "lookupType").value.as_deref().unwrap().starts_with("2 "), "a pair lookup");
    let text = format!("{pair:?}");
    assert!(text.contains("xAdvance -50") && text.contains("V ("), "the A–V pair names its glyphs: {text}");
    let subtable = child(child(pair, "subtables"), "0");
    assert!(subtable.offset.is_some_and(|o| o > 0 && o < shown[2].length), "subtables carry their offset");
}

/// The fields of the flat tables have the places the specification gives them; `hhea` has reserved numbers between two.
#[test]
fn the_fields_of_flat_tables_have_their_offsets() {
    let tables = vec![*b"head", *b"hhea", *b"maxp", *b"OS/2", *b"post"];
    let shown = show(&kerned(), &ShowOptions { tables, depth: None, glyph_names: false }).unwrap();
    for (nth, name, offset) in [
        (0, "version", 0),
        (0, "unitsPerEm", 18),
        (0, "xMin", 36),
        (0, "glyphDataFormat", 52),
        (1, "caretOffset", 22),
        (1, "metricDataFormat", 32),
        (1, "numberOfHMetrics", 34),
        (2, "numGlyphs", 4),
        (3, "usWeightClass", 4),
        (3, "ulUnicodeRange1", 42),
        (3, "achVendID", 58),
        (3, "usWinAscent", 74),
        (3, "usMaxContext", 94),
        (4, "isFixedPitch", 12),
        (4, "maxMemType1", 28),
    ] {
        assert_eq!(child(&shown[nth].root, name).offset, Some(offset), "{name}");
    }
}

#[test]
fn tables_show_counts_what_lies_below_the_depth() {
    let font = kerned();
    let shown = show(&font, &ShowOptions { tables: vec![*b"GPOS"], depth: Some(1), glyph_names: false }).unwrap();
    let lookup_list = child(&shown[0].root, "lookupList");
    assert!(lookup_list.children.is_empty() && lookup_list.more == 2, "lookupCount and lookups are counted, not shown");
    assert!(find(&shown, "GPOS.lookupList.lookups").is_err(), "a path below the depth is an error");

    let mut full = show(&font, &ShowOptions { tables: vec![*b"GPOS"], depth: None, glyph_names: false }).unwrap();
    prune(&mut full[0].root, 1);
    assert_eq!(full[0].root, shown[0].root, "pruning a full tree gives the shallow tree");

    let unknown = {
        let mut f = font.clone();
        f.insert(*b"zzzz", vec![1, 2, 3]);
        show(&f, &ShowOptions { tables: vec![*b"zzzz"], ..ShowOptions::default() }).unwrap()
    };
    assert!(!unknown[0].decoded && unknown[0].root.value.as_deref() == Some("3 bytes"));
    assert!(show(&font, &ShowOptions { tables: vec![*b"nope"], ..ShowOptions::default() }).is_err());
}

#[test]
fn records_that_share_one_long_string_stop_at_the_text_limit() {
    // 1,000 name records at one string of 30,000 characters: 30 MB of values from 72 KB.
    let mut name = Vec::new();
    for v in [0u16, 1_000, 12_006] {
        name.extend_from_slice(&v.to_be_bytes());
    }
    for id in 0..1_000u16 {
        for v in [3, 1, 0x409, id, 60_000, 0] {
            name.extend_from_slice(&v.to_be_bytes());
        }
    }
    name.extend([0, b'x'].repeat(30_000));
    let mut font = SfntFont::new(crate::sfnt::Flavour::TrueType);
    font.insert(*b"name", name);
    let shown = show(&font, &ShowOptions::default()).unwrap();
    assert!(shown[0].truncated);
    let strings = child(&shown[0].root, "nameRecord").children.iter().filter(|r| r.children.iter().any(|c| c.name == "string")).count();
    assert_eq!(strings, MAX_SHOW_TEXT / 30_000);
}

#[test]
fn tables_show_survives_damaged_tables() {
    let mut font = kerned();
    let gpos = font.get(*b"GPOS").unwrap().to_vec();
    for cut in [0, 3, 10, gpos.len() / 2] {
        font.insert(*b"GPOS", gpos[..cut].to_vec());
        font.insert(*b"head", vec![0; 10]);
        let shown = show(&font, &ShowOptions::default()).unwrap();
        let head = shown.iter().find(|t| t.tag == *b"head").unwrap();
        assert!(!head.decoded && head.error.is_some(), "a short head is reported, not decoded");
    }
    assert_eq!(date(0), "1904-01-01 00:00:00");
    assert_eq!(date(3_786_912_000), "2024-01-01 00:00:00");
    let (name, indices) = split_indices("lookups[3][12]").unwrap();
    assert_eq!((name, indices), ("lookups", vec![3, 12]));
    assert!(split_indices("lookups[x]").is_err() && split_indices("[3]").is_err());
}

#[test]
fn ranges_that_yield_no_glyph_are_still_charged() {
    use read_fonts::tables::layout::{ClassDef, CoverageTable};
    use read_fonts::{FontData, FontRead};

    // Format 2 with 1,000 ranges from glyph 5 to glyph 1: the layout of both kinds of table.
    let bytes: Vec<u8> = [2u16, 1000].into_iter().chain([5u16, 1, 0].into_iter().cycle().take(3000)).flat_map(u16::to_be_bytes).collect();
    let mut tree = Tree { max_depth: usize::MAX, base: bytes.as_ptr() as usize, table_len: bytes.len(), ..Tree::default() };
    let node = tree.class_def("classDef", ClassDef::read(FontData::new(&bytes)), &[]).unwrap();
    assert_eq!(node.children.len(), 1, "only classFormat");
    assert!(tree.work >= 1000, "{}", tree.work);
    let before = tree.work;
    let node = tree.coverage("coverage", CoverageTable::read(FontData::new(&bytes))).unwrap();
    assert!(node.children.is_empty());
    assert!(tree.work >= before + 1000, "{}", tree.work);
}
