#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]
//! A font in several files: every character in exactly one, and each file with what its characters need.

use std::collections::BTreeMap;

use glyphcraft_model::{Component, Features, Glyph, GlyphTable, Layer, Snippet};

use super::*;

const MASTER: &str = "m";

fn glyph(name: &str, codes: &[u32], parts: &[&str]) -> Arc<Glyph> {
    let mut layer = Layer::new(MASTER, 500.0);
    layer.shapes = parts.iter().map(|part| Shape::Component(Component::new(*part, 0.0, 0.0))).collect();
    let mut glyph = Glyph::new(name);
    glyph.unicodes = codes.to_vec();
    glyph.layers = vec![layer];
    Arc::new(glyph)
}

/// Latin, kana and three planes of Han, whose glyphs need others: `u20000` is drawn with `uni4E00`, which has an alternate;
/// `u20001` has one by its name and one by a rule; `u30000` with `a` make a ligature.
fn font() -> Font {
    let mut font = Font::new("Large");
    let mut masters = (*font.masters).clone();
    masters.truncate(1);
    masters[0].id = MASTER.into();
    font.masters = masters.into();
    let mut hidden = (*glyph("_stroke", &[], &[])).clone();
    hidden.export = false;
    font.glyphs = GlyphTable::from_glyphs(vec![
        glyph(".notdef", &[], &[]),
        glyph("space", &[0x20], &[]),
        glyph("a", &[0x61], &[]),
        glyph("i", &[0x69], &[]),
        glyph("a_i", &[], &[]),
        glyph("kaHira", &[0x304B], &[]),
        glyph("uni4E00", &[0x4E00], &["_stroke"]),
        glyph("uni4E00.alt", &[], &[]),
        // One drawing for a character of plane 0 and one of plane 2.
        glyph("uni4E01", &[0x4E01, 0x2F800], &[]),
        glyph("u20000", &[0x20000], &["uni4E00"]),
        glyph("u20001", &[0x20001], &[]),
        glyph("u20001.vert", &[], &[]),
        glyph("turned", &[], &["_stroke"]),
        glyph("u30000", &[0x30000], &[]),
        glyph("mixed", &[], &[]),
        Arc::new(hidden),
    ]);
    let code = "sub u20001 by turned;\nsub a u30000 by mixed;";
    font.features =
        Arc::new(Features { features: vec![Snippet { name: "calt".into(), code: code.into(), ..Snippet::default() }], ..Features::default() });
    font
}

fn names(font: &Font, file: &File) -> Vec<String> {
    file.glyphs.iter().map(|at| font.glyphs[*at].name.to_string()).collect()
}

/// The characters of each file, as its own font has them.
fn characters(font: &Font, split: &Split) -> BTreeMap<u32, Vec<usize>> {
    let mut out: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
    for at in 0..split.files.len() {
        let own = font_of(font, split, at);
        for code in own.glyphs.iter().filter(|glyph| glyph.export).flat_map(|glyph| glyph.unicodes.clone()) {
            out.entry(code).or_default().push(at);
        }
    }
    out
}

#[test]
fn each_character_is_in_one_file_with_all_it_needs() {
    let (font, data) = (font(), GlyphData::new().unwrap());
    assert!(split(&font, &data, &[], 15).is_none(), "15 glyphs are exported");
    let parts = split(&font, &data, &[], 10).unwrap();
    assert_eq!(parts.files.len(), 3);
    let all = characters(&font, &parts);
    assert_eq!(all.len(), 10, "{all:?}");
    assert!(all.values().all(|files| files.len() == 1), "{all:?}");
    assert_eq!((all[&0x4E01].as_slice(), all[&0x2F800].as_slice()), ([0].as_slice(), [1].as_slice()));
    for (at, file) in parts.files.iter().enumerate() {
        let own = names(&font, file);
        assert!(file.count <= 10 && own.iter().any(|name| name == ".notdef"), "{own:?}");
        assert_eq!(file.count, own.len());
        let made = font_of(&font, &parts, at);
        let has = |name: &str| made.glyph(name).is_some_and(|glyph| glyph.export);
        let needs = [
            ("a_i", ["a", "i"].as_slice()),
            ("uni4E00", &["u20000"]),
            ("uni4E00.alt", &["uni4E00"]),
            ("u20001.vert", &["u20001"]),
            ("turned", &["u20001"]),
        ];
        for (needed, by) in needs {
            assert!(!by.iter().all(|name| has(name)) || has(needed), "{needed} is missing in file {at}: {own:?}");
        }
        assert!(made.glyphs.iter().filter(|glyph| !glyph.export && glyph.name != "_stroke").all(|glyph| glyph.unicodes.is_empty()));
    }
    // The letters of the ligature are in two files, so no file has the rule; its glyph isn't lost.
    assert_eq!(parts.rules_apart, 1);
    assert!(parts.files.iter().any(|file| names(&font, file).iter().any(|name| name == "mixed")));
    let suffixes: Vec<&str> = parts.files.iter().map(|file| file.suffix.as_str()).collect();
    assert_eq!(suffixes, ["", "Ext B", "Ext G"]);
}

#[test]
fn a_moved_block_goes_where_it_was_put_and_only_where_it_fits() {
    let (font, data) = (font(), GlyphData::new().unwrap());
    let first = split(&font, &data, &[], 10).unwrap();
    let kana = first.files[0].blocks.iter().find(|block| block.name == "Hiragana").unwrap();
    assert!(kana.fits.contains(&2), "{kana:?}");
    let mut wanted: Vec<Vec<String>> = first.files.iter().map(|file| file.blocks.iter().map(|block| block.name.clone()).collect()).collect();
    wanted[0].retain(|name| name != "Hiragana");
    wanted[2].push("Hiragana".into());
    let moved = split(&font, &data, &wanted, 10).unwrap();
    let all = characters(&font, &moved);
    assert_eq!(all[&0x304B], [2]);
    assert!(all.values().all(|files| files.len() == 1), "{all:?}");
    // A limit that leaves no room in the others.
    let full = split(&font, &data, &[], 8).unwrap();
    assert!(characters(&font, &full).values().all(|files| files.len() == 1));
    let kana = full.files.iter().flat_map(|file| &file.blocks).find(|block| block.name == "Hiragana").unwrap();
    assert!(kana.fits.iter().all(|at| full.files[*at].count < 8), "{kana:?}");
}
