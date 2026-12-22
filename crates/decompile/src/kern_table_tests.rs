use std::sync::Arc;

use glyphcraft_compile::{Options, compile_ttf};
use glyphcraft_model::{Font, Snippet};
use skrifa::raw::FontRef;
use write_fonts::FontBuilder;
use write_fonts::types::Tag;

use crate::{MASTER, decompile};

/// Coverage bits of a Microsoft subtable.
const HORIZONTAL: u16 = 0b1;
const MINIMUM: u16 = 0b10;
const CROSS_STREAM: u16 = 0b100;
const OVERRIDE: u16 = 0b1000;

fn push(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_be_bytes());
}

/// A Microsoft format 0 subtable; `flags` are coverage bits.
pub(crate) fn ms_subtable(flags: u16, pairs: &[(u16, u16, i16)]) -> Vec<u8> {
    let mut out = Vec::new();
    push(&mut out, 0);
    push(&mut out, (14 + 6 * pairs.len()) as u16);
    push(&mut out, flags);
    push(&mut out, pairs.len() as u16);
    for _ in 0..3 {
        push(&mut out, 0);
    }
    for &(l, r, v) in pairs {
        push(&mut out, l);
        push(&mut out, r);
        push(&mut out, v as u16);
    }
    out
}

pub(crate) fn ms_table(subtables: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    push(&mut out, 0);
    push(&mut out, subtables.len() as u16);
    subtables.iter().for_each(|s| out.extend_from_slice(s));
    out
}

/// An Apple format 0 subtable; `flags` is the coverage's high byte.
pub(crate) fn apple_subtable(flags: u16, pairs: &[(u16, u16, i16)]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(16 + 6 * pairs.len() as u32).to_be_bytes());
    push(&mut out, flags);
    push(&mut out, 0);
    push(&mut out, pairs.len() as u16);
    for _ in 0..3 {
        push(&mut out, 0);
    }
    for &(l, r, v) in pairs {
        push(&mut out, l);
        push(&mut out, r);
        push(&mut out, v as u16);
    }
    out
}

pub(crate) fn apple_table(subtables: &[Vec<u8>]) -> Vec<u8> {
    let mut out = 0x0001_0000u32.to_be_bytes().to_vec();
    out.extend_from_slice(&(subtables.len() as u32).to_be_bytes());
    subtables.iter().for_each(|s| out.extend_from_slice(s));
    out
}

/// A font (A–Z, a–z, no GPOS unless `font` kerns) with `kern` as its legacy kern table, and its
/// glyph order.
pub(crate) fn with_kern(font: &Font, kern: Vec<u8>) -> (Vec<u8>, Vec<String>) {
    let compiled = compile_ttf(font, &Options::default()).unwrap();
    let base = FontRef::new(&compiled.bytes).unwrap();
    let mut builder = FontBuilder::new();
    builder.add_raw(Tag::new(b"kern"), kern);
    builder.copy_missing_tables(base);
    (builder.build(), compiled.glyph_order)
}

fn gid(order: &[String], name: &str) -> u16 {
    order.iter().position(|n| n == name).unwrap() as u16
}

fn glyph_ids() -> (u16, u16, u16, u16) {
    let order = compile_ttf(&Font::new("Kern Test"), &Options::default()).unwrap().glyph_order;
    (gid(&order, "A"), gid(&order, "V"), gid(&order, "T"), gid(&order, "o"))
}

#[test]
fn a_font_with_only_a_kern_table_opens_with_its_pairs_added_up_across_subtables() {
    let (a, v, t, o) = glyph_ids();
    let kern = ms_table(&[
        ms_subtable(HORIZONTAL, &[(a, v, -50), (v, a, -20)]),
        ms_subtable(HORIZONTAL, &[(a, v, -10)]),
        // Not read: cross-stream, minimum, vertical.
        ms_subtable(HORIZONTAL | CROSS_STREAM, &[(t, o, -99)]),
        ms_subtable(HORIZONTAL | MINIMUM, &[(t, o, -98)]),
        ms_subtable(0, &[(t, o, -97)]),
    ]);
    let (bytes, _) = with_kern(&Font::new("Kern Test"), kern);
    let d = decompile(&bytes, None).unwrap();
    let kerning = &d.font.kerning.ltr;
    assert_eq!(kerning.get(MASTER, "A", "V"), Some(-60.0));
    assert_eq!(kerning.get(MASTER, "V", "A"), Some(-20.0));
    assert_eq!(kerning.get(MASTER, "T", "o"), None);
    assert!(d.warnings.iter().any(|w| w.starts_with("3 kern table subtables were not read")), "{:?}", d.warnings);
    assert!(!d.warnings.iter().any(|w| w.starts_with("tables not read") && w.contains("kern")), "{:?}", d.warnings);
    // An export has the kern table again.
    let again = compile_ttf(&d.font, &Options::default()).unwrap().bytes;
    assert!(FontRef::new(&again).unwrap().table_data(Tag::new(b"kern")).is_some());
}

/// Shapers leave the kern table alone when GPOS has a `kern` feature, even one that kerns only in
/// context.
#[test]
fn a_contextual_kern_feature_wins_over_the_kern_table() {
    let (a, v, ..) = glyph_ids();
    let mut font = Font::new("Kern Test");
    let code = glyphcraft_model::Snippet { name: "kern".into(), code: "pos A' -20 V;".into(), ..Default::default() };
    Arc::make_mut(&mut font.features).features.push(code);
    let (bytes, _) = with_kern(&font, ms_table(&[ms_subtable(HORIZONTAL, &[(a, v, -50)])]));
    let d = decompile(&bytes, None).unwrap();
    assert!(d.font.kerning.is_empty(), "{:?}", d.font.kerning);
    assert!(d.warnings.iter().any(|w| w.starts_with("tables not read") && w.contains("kern")), "{:?}", d.warnings);
}

#[test]
fn an_override_subtable_replaces_the_sum_so_far() {
    let (a, v, ..) = glyph_ids();
    let kern = ms_table(&[ms_subtable(HORIZONTAL, &[(a, v, -50)]), ms_subtable(HORIZONTAL | OVERRIDE, &[(a, v, -15)])]);
    let (bytes, _) = with_kern(&Font::new("Kern Test"), kern);
    let d = decompile(&bytes, None).unwrap();
    assert_eq!(d.font.kerning.ltr.get(MASTER, "A", "V"), Some(-15.0));
}

#[test]
fn an_apple_kern_table_reads_its_horizontal_format_0_subtables() {
    let (a, v, t, o) = glyph_ids();
    let kern = apple_table(&[
        apple_subtable(0, &[(a, v, -40)]),
        // Vertical, cross-stream and variation subtables are not read.
        apple_subtable(0x8000, &[(t, o, -30)]),
        apple_subtable(0x4000, &[(t, o, -31)]),
        apple_subtable(0x2000, &[(t, o, -32)]),
    ]);
    let (bytes, _) = with_kern(&Font::new("Kern Test"), kern);
    let d = decompile(&bytes, None).unwrap();
    assert_eq!(d.font.kerning.ltr.get(MASTER, "A", "V"), Some(-40.0));
    assert_eq!(d.font.kerning.ltr.get(MASTER, "T", "o"), None);
    assert!(d.warnings.iter().any(|w| w.starts_with("3 kern table subtables were not read")), "{:?}", d.warnings);
}

#[test]
fn a_truncated_kern_table_is_a_warning() {
    let (a, v, ..) = glyph_ids();
    let whole = ms_table(&[ms_subtable(HORIZONTAL, &[(a, v, -50), (v, a, -20)])]);
    for len in [3, whole.len() - 4] {
        let (bytes, _) = with_kern(&Font::new("Kern Test"), whole[..len].to_vec());
        let d = decompile(&bytes, None).unwrap();
        assert!(d.font.kerning.ltr.get(MASTER, "A", "V").is_none());
        assert!(d.warnings.iter().any(|w| w.contains("kern table")), "{len}: {:?}", d.warnings);
    }
}

#[test]
fn gpos_kerning_wins_over_the_kern_table() {
    let (a, v, ..) = glyph_ids();
    let mut font = Font::new("Kern Test");
    Arc::make_mut(&mut font.kerning).ltr.set("m01", "A", "V", -40.0);
    let (bytes, _) = with_kern(&font, ms_table(&[ms_subtable(HORIZONTAL, &[(a, v, -50), (v, a, -20)])]));
    let d = decompile(&bytes, None).unwrap();
    assert_eq!(d.font.kerning.ltr.get(MASTER, "A", "V"), Some(-40.0));
    assert_eq!(d.font.kerning.ltr.get(MASTER, "V", "A"), None);
    assert!(d.warnings.iter().any(|w| w.starts_with("tables not read") && w.contains("kern")), "{:?}", d.warnings);
}

#[test]
fn a_kern_feature_the_kerning_cannot_hold_still_wins_over_the_kern_table() {
    let (a, v, ..) = glyph_ids();
    let mut font = Font::new("Kern Test");
    // Contextual kerning stays feature code; the table's pairs beside it would kern twice.
    let code = Snippet { name: "kern".into(), code: "pos A' -20 V;".into(), ..Default::default() };
    Arc::make_mut(&mut font.features).features.push(code);
    let (bytes, _) = with_kern(&font, ms_table(&[ms_subtable(HORIZONTAL, &[(a, v, -50)])]));
    let d = decompile(&bytes, None).unwrap();
    assert!(d.font.kerning.is_empty(), "{:?}", d.font.kerning);
    assert!(d.warnings.iter().any(|w| w.starts_with("tables not read") && w.contains("kern")), "{:?}", d.warnings);
}
