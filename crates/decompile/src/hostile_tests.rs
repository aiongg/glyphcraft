//! Damaged and hostile tables for the readers of an opened font: whatever a table holds, opening
//! gives an error or a document within the model's limits, soon, and never panics.
//!
//! Each sweep takes a compiled font that opens and damages one table at a time: cut short, with
//! single bytes and 16-bit fields replaced, and with its bytes repeated behind it.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use glyphcraft_compile::var::{VariableOptions, compile_variable};
use glyphcraft_compile::{Flavour, Options, compile, compile_ttf};
use glyphcraft_container::gzip::gzip;
use glyphcraft_model::Font;
use glyphcraft_model::plist::{Number, Value};
use skrifa::raw::types::Tag;
use skrifa::raw::{FontRef, TableProvider};

use crate::cbdt::tests as cbdt;
use crate::svg::tests as svg;
use crate::{anchors, fea, feature_variations, kern_table, math, meta, variable};

/// The longest one font may take to open.
const LIMIT: Duration = Duration::from_secs(2);
/// How far into a table bytes and 16-bit fields are replaced.
const BYTES: usize = 512;
const FIELDS: usize = 256;

fn table(font: &[u8], tag: &[u8; 4]) -> Vec<u8> {
    FontRef::new(font).unwrap().table_data(Tag::new(tag)).unwrap().as_bytes().to_vec()
}

/// `font` with `data` as its table `tag`.
fn with_table(font: &[u8], tag: &[u8; 4], data: Vec<u8>) -> Vec<u8> {
    let mut b = write_fonts::FontBuilder::new();
    b.add_raw(write_fonts::types::Tag::new(tag), data);
    b.copy_missing_tables(FontRef::new(font).unwrap());
    b.build()
}

/// Opens `font`, which has `glyphs` glyphs, and checks how long it takes and what it gives.
/// `what` says what was done to it.
fn open(font: &[u8], glyphs: usize, what: &str) {
    let started = Instant::now();
    let opened = crate::decompile(font, None);
    let mut took = started.elapsed();
    // The fastest of three, so a busy machine does not decide.
    for _ in 0..2 {
        if took < LIMIT {
            break;
        }
        let started = Instant::now();
        let _ = crate::decompile(font, None);
        took = took.min(started.elapsed());
    }
    assert!(took < LIMIT, "{what}: opening took {took:?}");
    if let Ok(d) = opened {
        d.font.check().unwrap_or_else(|e| panic!("{what}: the opened font is not valid: {e}"));
        assert!(d.font.glyphs.len() <= glyphs, "{what}: {} glyphs from {glyphs}", d.font.glyphs.len());
    }
}

/// Opens `font` with each table in `tags` damaged in every way.
fn sweep(font: &[u8], tags: &[&[u8; 4]]) {
    let glyphs = usize::from(FontRef::new(font).unwrap().maxp().unwrap().num_glyphs());
    crate::decompile(font, None).unwrap();
    for tag in tags {
        let name = String::from_utf8_lossy(*tag).into_owned();
        let good = table(font, tag);
        assert!(!good.is_empty(), "{name}");
        let try_with = |data: Vec<u8>, what: String| open(&with_table(font, tag, data), glyphs, &format!("`{name}` {what}"));
        for len in (0..good.len()).step_by((good.len() / 200).max(1)) {
            try_with(good[..len].to_vec(), format!("cut to {len} bytes"));
        }
        for at in 0..good.len().min(BYTES) {
            for value in [0x00, 0xFF] {
                if good[at] != value {
                    let mut bad = good.clone();
                    bad[at] = value;
                    try_with(bad, format!("with byte {at} set to {value:#04x}"));
                }
            }
        }
        for at in (0..good.len().saturating_sub(1).min(FIELDS)).step_by(2) {
            let mut bad = good.clone();
            bad[at..at + 2].fill(0xFF);
            try_with(bad, format!("with the field at {at} set to 0xffff"));
        }
        let repeated: Vec<u8> = good.iter().copied().cycle().take(1 << 20).collect();
        try_with(repeated, "repeated to 1 MiB".into());
    }
}

fn plain(font: &Font) -> Vec<u8> {
    compile_ttf(font, &Options::default()).unwrap().bytes
}

fn words(list: &[u16]) -> Vec<u8> {
    list.iter().flat_map(|w| w.to_be_bytes()).collect()
}

#[test]
fn math() {
    sweep(&plain(&math::tests::math_font()), &[b"MATH"]);
}

#[test]
fn colour_bitmaps() {
    let (f, assets) = cbdt::source();
    let both = compile_ttf(&f, &cbdt::options(assets)).unwrap().bytes;
    sweep(&cbdt::rebuilt(&both, &[b"CBDT", b"CBLC"], &[]), &[b"sbix"]);
    sweep(&cbdt::rebuilt(&both, &[b"sbix"], &[]), &[b"CBDT", b"CBLC"]);
}

#[test]
fn svg_documents() {
    let base = svg::base();
    let a = svg::gid(&base, "A");
    let shared = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg"><g id="glyph{a}"><path d="M0 0H9V9Z"/></g><g id="glyph{}"><path d="M0 0H5V5Z"/></g></svg>"##,
        a + 1
    );
    let alone = br#"<svg xmlns="http://www.w3.org/2000/svg"><path d="M0 0L5 5V0Z"/></svg>"#;
    let docs = [(a, a + 1, shared.into_bytes()), (a + 2, a + 2, gzip(alone)), (a + 3, a + 3, alone.to_vec())];
    sweep(&svg::with_svg(&base, svg::svg_table(&docs)), &[b"SVG "]);
}

#[test]
fn design_languages() {
    let f = meta::tests::languages();
    sweep(&compile(&f, &f.default_target().unwrap(), Flavour::TrueType, &Options::default()).unwrap().bytes, &[b"meta"]);
}

#[test]
fn kern_tables() {
    use kern_table::tests::{apple_subtable, apple_table, ms_subtable, ms_table, with_kern};
    let f = Font::new("Kern Test");
    let pairs = [(5, 9, -50), (9, 5, -20), (9, 6, 30)];
    // A Microsoft subtable of format 2: two left and two right classes of one glyph each.
    let classes: [u16; 21] = [
        0, 42, 0x0201, // version, length, format 2 and horizontal
        4, 14, 22, 30, // row width, left and right class tables, the array
        5, 2, 30, 34, // left: first glyph, count, offsets of the rows
        9, 2, 0, 2, // right: first glyph, count, offsets in a row
        0, 0xFFCE, 0, 0xFFEC, // the array
        0, 0,
    ];
    for kern in [
        ms_table(&[ms_subtable(1, &pairs), ms_subtable(9, &pairs)]),
        ms_table(&[words(&classes), ms_subtable(1, &pairs)]),
        apple_table(&[apple_subtable(0, &pairs), apple_subtable(0, &pairs)]),
    ] {
        sweep(&with_kern(&f, kern).0, &[b"kern"]);
    }
}

/// Mark, mark-to-mark, ligature and cursive attachment, ligature carets and glyph classes.
#[test]
fn attachment() {
    use anchors::tests::{add_anchor, marked};
    let mut f = marked();
    add_anchor(&mut f, "f_i", "caret_1", 300.0, 0.0);
    add_anchor(&mut f, "c", "exit", 500.0, 100.0);
    add_anchor(&mut f, "d", "entry", 0.0, 100.0);
    add_anchor(&mut f, "d", "exit", 550.0, 120.0);
    sweep(&plain(&f), &[b"GPOS", b"GDEF"]);
}

/// Kerning, attachment, carets and feature code whose values vary, through `GDEF`'s store.
#[test]
fn variable_layout() {
    let mut f = fea::tests::variable_source();
    let kerning = Arc::make_mut(&mut f.kerning);
    kerning.ltr.set("thin", "a", "b", -10.0);
    kerning.ltr.set("black", "a", "b", -40.0);
    let bytes = compile_variable(&f, None, &Options::default(), &VariableOptions::default()).unwrap().compiled.bytes;
    sweep(&bytes, &[b"GPOS", b"GDEF"]);
}

#[test]
fn feature_variation_records() {
    use feature_variations::tests::{build, with_alternates};
    sweep(&build(&with_alternates()).compiled.bytes, &[b"GSUB"]);
}

#[test]
fn cross_axis_stores() {
    const FULL: &[(f64, f64)] = &[(-1.0, -1.0), (0.0, 0.0), (0.5, 0.75), (1.0, 1.0)];
    let region = |a: (f64, f64, f64), b: (f64, f64, f64)| vec![a, b];
    let any = (0.0, 0.0, 0.0);
    let bytes = variable::tests::avar2_font(
        &[(b"wght", 100.0, 400.0, 900.0), (b"wdth", 75.0, 100.0, 125.0)],
        &[FULL, FULL],
        &[
            vec![(region(any, (-1.0, -1.0, 0.0)), 2048), (region((0.0, 0.5, 1.0), (0.0, 1.0, 1.0)), 700)],
            vec![(region((0.0, 0.5, 1.0), any), -4096), (region((0.5, 1.0, 1.0), any), -8192)],
        ],
    );
    sweep(&bytes, &[b"avar"]);
}

/// Coverage ranges that overlap list far more glyphs than the font has.
#[test]
fn overlapping_coverage_ranges_are_not_walked_to_their_end() {
    let coverage = |ranges: u16| -> Vec<u16> {
        let mut out = vec![2, ranges];
        (0..ranges).for_each(|_| out.extend([0, 0xFFFF, 0]));
        out
    };

    // `MATH`: a glyph info table with italic corrections for 65,535 ranges of every glyph id.
    let mut list = vec![1, 0, 0, 10, 0]; // version, constants, glyph info, variants
    list.extend([8, 0, 0, 0]); // the italic corrections
    list.extend([8, 1, 50, 0]); // coverage, one value
    list.extend(coverage(u16::MAX));
    let base = plain(&Font::new("Ranges"));
    let glyphs = usize::from(FontRef::new(&base).unwrap().maxp().unwrap().num_glyphs());
    open(&with_table(&base, b"MATH", words(&list)), glyphs, "`MATH` with overlapping ranges");

    // `GSUB`: a feature variation that substitutes through 4,000 ranges of every glyph id.
    let mut list = vec![1, 1, 14, 16, 76, 0, 28]; // version, scripts, features, lookups, variations
    list.push(0); // no script
    list.extend([1, 0x7276, 0x726E, 8, 0, 0]); // the feature `rvrn` without lookups
    list.extend([1, 0, 0, 1, 0, 16, 0, 30]); // one record: conditions, substitution
    list.extend([1, 0, 6, 1, 0, 0x2000, 0x4000]); // the first axis from 0.5 to 1
    list.extend([1, 0, 1, 0, 0, 12, 0, 1, 0]); // feature 0 becomes one with lookup 0
    assert_eq!(list.len(), 38);
    list.extend([1, 4, 1, 0, 1, 8, 1, 6, 1]); // one single substitution, each glyph by the next
    list.extend(coverage(4_000));
    let base = feature_variations::tests::build(&feature_variations::tests::with_alternates()).compiled.bytes;
    let glyphs = usize::from(FontRef::new(&base).unwrap().maxp().unwrap().num_glyphs());
    open(&with_table(&base, b"GSUB", words(&list)), glyphs, "`GSUB` with overlapping ranges");

    // `GSUB` of a font with vertical metrics: a `vrt2` lookup through 65,535 ranges of every glyph id.
    let mut list = vec![1, 0, 10, 12, 26, 0]; // version, scripts, features, lookups, no script
    list.extend([1, 0x7672, 0x7432, 8, 0, 1, 0]); // the feature `vrt2` with lookup 0
    list.extend([1, 4, 1, 0, 1, 8, 1, 6, 1]); // one single substitution, each glyph by the next
    list.extend(coverage(u16::MAX));
    let mut upright = Font::new("Upright");
    for (name, value) in [("vheaVertAscender", 500), ("vheaVertDescender", -500), ("vheaVertLineGap", 0)] {
        Arc::make_mut(&mut upright.info).params.set(name, Value::Number(Number::int(value)));
    }
    let base = plain(&upright);
    assert!(FontRef::new(&base).unwrap().vhea().is_ok());
    let glyphs = usize::from(FontRef::new(&base).unwrap().maxp().unwrap().num_glyphs());
    open(&with_table(&base, b"GSUB", words(&list)), glyphs, "`vrt2` with overlapping ranges");
}

/// Rules that name every glyph id there is, in a font with few glyphs, are noted once per id.
#[test]
fn glyph_ids_past_the_fonts_glyphs_are_noted_in_one_pass() {
    let mut list = vec![1, 0, 10, 12, 14]; // version, scripts, features, lookups
    list.extend([0, 0]); // no script, no feature
    list.extend([1, 4, 1, 0, 1, 8]); // one single substitution
    list.extend([1, 6, 1]); // each glyph by the next
    list.extend([2, 1, 0, 0xFFFF, 0]); // one range of every glyph id
    let base = plain(&Font::new("Past The End"));
    let glyphs = usize::from(FontRef::new(&base).unwrap().maxp().unwrap().num_glyphs());
    open(&with_table(&base, b"GSUB", words(&list)), glyphs, "`GSUB` with every glyph id");
}

/// The carets of a ligature can share one caret table.
#[test]
fn a_ligature_of_many_carets_opens_soon() {
    const CARETS: u16 = 30_000;
    let mut list = vec![1, 0, 0, 0, 12, 0]; // version, classes, attachment points, carets, mark classes
    list.extend([6, 1, 12]); // coverage, one ligature
    list.extend([1, 1, 1]); // glyph 1
    list.push(CARETS);
    list.extend((0..CARETS).map(|_| 2 * (CARETS + 1)));
    list.extend([1, 100]); // the caret, at 100
    let base = plain(&Font::new("Carets"));
    let glyphs = usize::from(FontRef::new(&base).unwrap().maxp().unwrap().num_glyphs());
    let bytes = with_table(&base, b"GDEF", words(&list));
    open(&bytes, glyphs, "`GDEF` with many carets");
    assert_eq!(crate::decompile(&bytes, None).unwrap().font.glyphs.as_arcs()[1].layers[0].anchors.len(), usize::from(CARETS));
}
