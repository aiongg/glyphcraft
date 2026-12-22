#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
//! What the `CFF2` contents take from compiled masters and CID-keyed sources.

use super::*;

#[test]
fn merged_cff_masters_keep_their_fractional_coordinates() {
    let ops = |x: f64| vec![PathOp::MoveTo((x, 0.0)), PathOp::LineTo((x + 100.0, 0.0)), PathOp::LineTo((x + 100.0, 700.0))];
    let locations = vec![vec![0.0], vec![1.0]];
    let glyph = CompiledSources { glyph: "a".into(), locations: locations.clone(), ops: vec![ops(10.5), ops(20.25)], hints: vec![None, None] };
    let privates: Vec<MasterPrivate> = locations.into_iter().map(|l| (l, PrivateDict::default())).collect();
    let mut warnings = Vec::new();
    let font = cff2_from_compiled(1, &[glyph], &privates, 1000, &mut warnings).unwrap();
    let BlendOp::MoveTo((x, _)) = &font.glyphs[0].path[0] else { panic!("{:?}", font.glyphs[0].path) };
    assert_eq!((x.default, x.deltas.clone()), (10.5, vec![9.75]));
    assert!(warnings.is_empty(), "{warnings:?}");
}

#[test]
fn glyphs_made_from_a_glyph_share_its_font_dict() {
    let dicts = FontDicts { subfonts: vec![("Latin".into(), None), ("Kana".into(), None)], of_glyph: HashMap::from([("ka".to_string(), 1)]) };
    let single = |name: &str| CubicSources { glyph: name.into(), locations: vec![vec![0.0]], paths: vec![Vec::new()], ..CubicSources::default() };
    let glyphs = [".notdef", "ka", "ka.BRACKET.varAlt01", "ka.color0", "ki", "ka.alt"].map(single);
    let masters = [(vec![0.0], PrivateDict::default())];
    let mut warnings = Vec::new();
    let font = cff2_font(1, &glyphs, &masters, 1000, None, Some(&dicts), Cff2Rounding::Whole, &mut warnings).unwrap();
    assert_eq!(font.fd_select, vec![0, 1, 1, 1, 0, 0]);
    assert_eq!(warnings, vec!["`ki`, `ka.alt` belong to no sub-font, so they are written with sub-font 0".to_string()]);
}
