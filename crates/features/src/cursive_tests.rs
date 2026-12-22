//! Cursive pairs: suffixed anchor names, writing directions and lookup order.
//!
//! The cases are ported from ufo2ft (https://github.com/googlefonts/ufo2ft), MIT License,
//! `tests/featureWriters/cursFeatureWriter_test.py` at commit
//! 541fd0e8a1739f48f334ad95af1d74b6aaaffb56; they compare attachments, not feature code. One
//! difference: of an anchor name repeated in a glyph GlyphCraft keeps the last position, as the
//! mark writer does, where ufo2ft's cursive writer takes the first.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use write_fonts::tables::gsub::{Gsub, SingleSubst, SingleSubstFormat2, SubstitutionLookup, SubstitutionLookupList};
use write_fonts::tables::layout::{CoverageFormat1, CoverageTable, Lookup};

use super::tests::{describe, glyph, names, write};
use super::*;

type Spec<'a> = (&'a str, u32, &'a [(&'a str, f64, f64)]);

/// A font of the glyphs given as (name, code point or 0 for none, anchors).
fn input(glyphs: &[Spec]) -> MarkInput {
    let glyphs = glyphs.iter().map(|(name, cp, anchors)| glyph(name, if *cp == 0 { &[] } else { std::slice::from_ref(cp) }, None, None, anchors));
    MarkInput { glyphs: glyphs.collect(), ..Default::default() }
}

fn lines(input: &MarkInput) -> Vec<String> {
    let out = write(input, MarkTags::default());
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    assert_eq!(out.curs_lookups, out.lookups);
    out.gpos.map(|gpos| describe(&gpos, &names(input))).unwrap_or_default()
}

/// ufo2ft's `a`, `b` and `c`: an exit, both, an entry.
fn abc(cps: [u32; 3]) -> Vec<Spec<'static>> {
    vec![
        ("a", cps[0], &[("exit", 100.0, 200.0)]),
        ("b", cps[1], &[("entry", 0.0, 200.0), ("exit", 111.0, 200.0)]),
        ("c", cps[2], &[("entry", 100.0, 200.0)]),
    ]
}

const LATIN: [u32; 3] = [0x61, 0x62, 0x63];

#[test]
fn each_suffix_gets_a_lookup_per_direction_the_plain_pair_first() {
    let mut glyphs = abc(LATIN);
    glyphs.extend([
        ("d", 0x64, &[("entry.1", 100.0, 200.0), ("exit.1", 0.0, 300.0)][..]),
        ("e", 0x65, &[("entry.1", 100.0, 200.0)]),
        ("f", 0x66, &[("exit.1", 0.0, 300.0), ("exit.2", 0.0, 400.0)]),
        ("g", 0x67, &[("entry.2", 100.0, 200.0)]),
        ("alef-ar", 0, &[("entry", 100.0, 200.0), ("exit", 0.0, 200.0), ("exit.1", 0.0, 300.0)]),
        ("beh-ar", 0x628, &[("entry.1", 100.0, 200.0), ("exit.1", 0.0, 200.0), ("exit.2", 0.0, 100.0)]),
        ("heh-ar", 0x647, &[("entry", 100.0, 100.0), ("entry.2", 100.0, 200.0)]),
    ]);
    assert_eq!(
        lines(&input(&glyphs)),
        [
            "0 curs 8 - a - 100,200",
            "0 curs 8 - b 0,200 111,200",
            "0 curs 8 - c 100,200 -",
            "1 curs 9 - alef-ar 100,200 0,200",
            "1 curs 9 - heh-ar 100,100 -",
            "2 curs 8 - d 100,200 0,300",
            "2 curs 8 - e 100,200 -",
            "2 curs 8 - f - 0,300",
            "3 curs 9 - alef-ar - 0,300",
            "3 curs 9 - beh-ar 100,200 0,200",
            "4 curs 8 - f - 0,400",
            "4 curs 8 - g 100,200 -",
            "5 curs 9 - beh-ar - 0,100",
            "5 curs 9 - heh-ar 100,200 -",
        ]
    );
}

#[test]
fn a_direction_suffix_overrides_the_direction_of_the_script() {
    let mut glyphs = abc(LATIN);
    glyphs.extend([
        ("d", 0x64, &[("exit.RTL", 110.0, 210.0)][..]),
        ("e", 0x65, &[("entry.RTL", 10.0, 210.0), ("exit.RTL", 121.0, 210.0)]),
        ("alef", 0x627, &[("entry", 100.0, 200.0)]),
        ("heh", 0x647, &[("entry.LTR", 110.0, 210.0)]),
        ("waw", 0x648, &[("exit.LTR", 10.0, 210.0)]),
    ]);
    assert_eq!(
        lines(&input(&glyphs)),
        [
            "0 curs 8 - a - 100,200",
            "0 curs 8 - b 0,200 111,200",
            "0 curs 8 - c 100,200 -",
            "1 curs 9 - alef 100,200 -",
            "2 curs 8 - heh 110,210 -",
            "2 curs 8 - waw - 10,210",
            "3 curs 9 - d - 110,210",
            "3 curs 9 - e 10,210 121,210",
        ]
    );
}

#[test]
fn a_suffix_needs_both_an_entry_and_an_exit() {
    let glyphs: [Spec; 3] =
        [("a", 0x61, &[("entry", 0.0, 0.0), ("exit.1", 0.0, 0.0)]), ("b", 0x62, &[("entry.2", 0.0, 0.0)]), ("c", 0x63, &[("exit.3", 0.0, 0.0)])];
    assert!(lines(&input(&glyphs)).is_empty());
}

/// A `GSUB` with one feature that substitutes `to` for `from`.
fn gsub(from: u16, to: u16) -> Vec<u8> {
    let coverage = CoverageTable::Format1(CoverageFormat1::new(vec![GlyphId16::new(from)]));
    let subst = SingleSubst::Format2(SingleSubstFormat2::new(coverage, vec![GlyphId16::new(to)]));
    let lookups = SubstitutionLookupList::new(vec![SubstitutionLookup::Single(Lookup::new(LookupFlag::empty(), vec![subst]))]);
    let features = FeatureList::new(vec![FeatureRecord::new(Tag::new(b"swsh"), Feature::new(None, vec![0]))]);
    write_fonts::dump_table(&Gsub::new(ScriptList::default(), features, lookups)).unwrap()
}

#[test]
fn a_glyph_the_feature_code_substitutes_for_a_left_to_right_one_is_left_to_right() {
    let mut glyphs = abc(LATIN);
    glyphs.push(("a.swsh", 0, &[("entry", 100.0, 200.0)]));
    let input = input(&glyphs);
    let code = gsub(0, 3);
    let generated = generate_marks(
        &MarkRequest { input: &input, master: "m01", tags: MarkTags::default(), limits: MarkLimits::default(), gsub: Some(&code) },
        &mut Vec::new(),
    )
    .unwrap();
    let flags: Vec<(u16, usize)> = generated
        .lookups
        .iter()
        .map(|l| {
            (
                l.flags.to_bits(),
                match &l.rules {
                    MarkRules::Cursive { glyphs } => glyphs.len(),
                    _ => 0,
                },
            )
        })
        .collect();
    assert_eq!(flags, [(8, 4)]);
    // Without the substitution the unencoded glyph is taken as right-to-left.
    assert_eq!(lines(&input).last().map(String::as_str), Some("1 curs 9 - a.swsh 100,200 -"));
}
