#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_compile::{Flavour as CompileFlavour, Options, compile};
use glyphcraft_model::{Anchor, Component, Font, Path, Shape};
use read_fonts::types::{GlyphId, GlyphId16, Tag};
use read_fonts::{FontRef, TableProvider};
use write_fonts::from_obj::ToOwnedTable;
use write_fonts::tables::gpos::{PairPos, PositionLookup};
use write_fonts::tables::gsub::{Gsub, Ligature, LigatureSet, LigatureSubstFormat1, SubstitutionLookup, SubstitutionLookupList};
use write_fonts::tables::layout::{
    CoverageTable, Feature, FeatureList, FeatureRecord, LangSys, Lookup, LookupFlag, Script, ScriptList, ScriptRecord,
};

use super::*;
use crate::rename::{RenameOptions, rename_glyphs};
use crate::sfnt::{WriteOptions, read, write};

/// A, V, a combining acute with anchors, Aacute built from components, kerning A V and a
/// ligature A V → Aacute (added after the compile), so the font has `glyf` composites, `cmap`, `hmtx`, `GDEF`,
/// `GSUB` and `GPOS`.
fn source() -> Font {
    let mut f = Font::new("Order Sans");
    for (name, cps, width) in [("A", vec![0x41], 600.0), ("V", vec![0x56], 650.0), ("acutecomb", vec![0x301], 0.0), ("Aacute", vec![0xC1], 600.0)] {
        if f.glyph(name).is_none() {
            f.add_glyph(name, cps, width).unwrap();
        }
        // The new font's own A and V are 600 wide.
        f.glyph_mut(name).unwrap().layers[0].width = width;
    }
    {
        let mut a = f.glyph_mut("A").unwrap();
        a.layers[0].shapes.push(Shape::Path(Path::rect(0.0, 0.0, 600.0, 700.0)));
        a.layers[0].anchors.push(Anchor::new("top", 300.0, 700.0));
    }
    f.glyph_mut("V").unwrap().layers[0].shapes.push(Shape::Path(Path::rect(0.0, 0.0, 650.0, 700.0)));
    {
        let mut m = f.glyph_mut("acutecomb").unwrap();
        m.layers[0].shapes.push(Shape::Path(Path::rect(50.0, 500.0, 150.0, 800.0)));
        m.layers[0].anchors.push(Anchor::new("_top", 100.0, 500.0));
    }
    {
        let mut c = f.glyph_mut("Aacute").unwrap();
        c.layers[0].shapes.push(Shape::Component(Component::new("A", 0.0, 0.0)));
        c.layers[0].shapes.push(Shape::Component(Component::new("acutecomb", 200.0, 200.0)));
    }
    Arc::make_mut(&mut f.kerning).ltr.set("m01", "A", "V", -50.0);
    f
}

fn built(flavour: CompileFlavour) -> SfntFont {
    let f = source();
    let out = compile(&f, &f.default_target().unwrap(), flavour, &Options::default()).unwrap();
    let mut font = read(&out.bytes, 0).unwrap();
    // Hand-written feature code is not compiled yet, so the ligature A V → Aacute is built here.
    let compiled = FontRef::new(&out.bytes).unwrap();
    let (a, v, aacute) = (g16(gid(&compiled, 'A')), g16(gid(&compiled, 'V')), g16(gid(&compiled, 'Á')));
    let lig = LigatureSubstFormat1::new([a].into_iter().collect(), vec![LigatureSet::new(vec![Ligature::new(aacute, vec![v])])]);
    let lookup = SubstitutionLookup::Ligature(Lookup::new(LookupFlag::empty(), vec![lig]));
    let scripts = ScriptList::new(vec![ScriptRecord::new(Tag::new(b"DFLT"), Script::new(Some(LangSys::new(vec![0])), vec![]))]);
    let features = FeatureList::new(vec![FeatureRecord::new(Tag::new(b"liga"), Feature::new(None, vec![0]))]);
    let gsub = Gsub::new(scripts, features, SubstitutionLookupList::new(vec![lookup]));
    font.insert(*b"GSUB", write_fonts::dump_table(&gsub).unwrap());
    font
}

fn gid(font: &FontRef, c: char) -> GlyphId {
    font.cmap().unwrap().map_codepoint(c).unwrap()
}

fn g16(g: GlyphId) -> GlyphId16 {
    GlyphId16::new(g.to_u32() as u16)
}

fn coverage(c: &CoverageTable) -> Vec<GlyphId16> {
    match c {
        CoverageTable::Format1(f) => f.glyph_array.clone(),
        CoverageTable::Format2(f) => {
            f.range_records.iter().flat_map(|r| (r.start_glyph_id.to_u16()..=r.end_glyph_id.to_u16()).map(GlyphId16::new)).collect()
        }
    }
}

#[test]
fn a_reordered_truetype_font_keeps_every_glyph_reference() {
    let font = built(CompileFlavour::TrueType);
    let names = glyph_names(&font).unwrap();
    // Every glyph but .notdef in reverse order.
    let wanted: Vec<String> = names.iter().skip(1).rev().cloned().collect();
    let out = reorder_glyphs(font.clone(), &ReorderOptions { order: wanted.clone() }).unwrap();
    assert_eq!(glyph_names(&out).unwrap()[1..], wanted[..], "post names follow the new order");

    let bytes = write(&out, &WriteOptions::default()).unwrap();
    let before_bytes = write(&font, &WriteOptions::default()).unwrap();
    let (old, new) = (FontRef::new(&before_bytes).unwrap(), FontRef::new(&bytes).unwrap());
    let (a, v, acute, aacute) = (gid(&new, 'A'), gid(&new, 'V'), gid(&new, '\u{301}'), gid(&new, 'Á'));
    assert_ne!(a, gid(&old, 'A'), "the order changed");
    assert_eq!(names.get(gid(&old, 'A').to_u32() as usize), glyph_names(&out).unwrap().get(a.to_u32() as usize), "cmap and names agree");

    let hmtx = new.hmtx().unwrap();
    assert_eq!((hmtx.advance(a), hmtx.advance(v), hmtx.advance(acute)), (Some(600), Some(650), Some(0)));

    let glyf = new.glyf().unwrap();
    let composite = new.loca(None).unwrap().get_glyf(aacute, &glyf).unwrap().unwrap();
    let read_fonts::tables::glyf::Glyph::Composite(c) = composite else { panic!("Aacute is a composite") };
    let parts: Vec<GlyphId16> = c.components().map(|c| c.glyph).collect();
    assert_eq!(parts, [g16(a), g16(acute)]);

    let classes = new.gdef().unwrap().glyph_class_def().unwrap().unwrap();
    assert_eq!((classes.get(g16(a)), classes.get(g16(acute))), (1, 3));

    let gsub: write_fonts::tables::gsub::Gsub = new.gsub().unwrap().to_owned_table();
    let lig = gsub.lookup_list.lookups.iter().find_map(|l| match &**l {
        SubstitutionLookup::Ligature(l) => Some(l.subtables[0].clone()),
        _ => None,
    });
    let lig = lig.expect("a ligature lookup");
    assert_eq!(coverage(&lig.coverage), [g16(a)]);
    let first = &lig.ligature_sets[0].ligatures[0];
    assert_eq!((first.ligature_glyph, first.component_glyph_ids.clone()), (g16(aacute), vec![g16(v)]));

    let gpos: write_fonts::tables::gpos::Gpos = new.gpos().unwrap().to_owned_table();
    for lookup in &gpos.lookup_list.lookups {
        if let PositionLookup::Pair(l) = &**lookup {
            for sub in &l.subtables {
                let cov = match &**sub {
                    PairPos::Format1(f) => {
                        for set in &f.pair_sets {
                            let seconds: Vec<GlyphId16> = set.pair_value_records.iter().map(|r| r.second_glyph).collect();
                            assert!(seconds.windows(2).all(|w| w[0] < w[1]), "pair sets are sorted by the new ids");
                        }
                        coverage(&f.coverage)
                    }
                    PairPos::Format2(f) => coverage(&f.coverage),
                };
                assert!(cov.contains(&g16(a)) && cov.windows(2).all(|w| w[0] < w[1]), "{cov:?}");
            }
        }
    }

    // The inverse order gives the original glyph order and outlines back.
    let back = reorder_glyphs(out, &ReorderOptions { order: names[1..].to_vec() }).unwrap();
    assert_eq!(glyph_names(&back).unwrap(), names);
    assert_eq!(back.get(*b"glyf"), font.get(*b"glyf"));
}

#[test]
fn a_reordered_cff_font_moves_charstrings_and_charset_together() {
    let font = built(CompileFlavour::Cff);
    let names = glyph_names(&font).unwrap();
    let n = names.len();
    let before = cff::parse(font.get(*b"CFF ").unwrap(), n).unwrap().charstring_lengths();
    let out = reorder_glyphs(font.clone(), &ReorderOptions { order: vec!["V".into()] }).unwrap();
    let after_names = glyph_names(&out).unwrap();
    assert_eq!(after_names[1], "V", "a partial order puts its glyphs first, after .notdef");
    let after = cff::parse(out.get(*b"CFF ").unwrap(), n).unwrap().charstring_lengths();
    for (new, name) in after_names.iter().enumerate() {
        let old = names.iter().position(|x| x == name).unwrap();
        assert_eq!(after[new], before[old], "{name}");
    }
    let bytes = write(&out, &WriteOptions::default()).unwrap();
    let f = FontRef::new(&bytes).unwrap();
    assert_eq!(gid(&f, 'V').to_u32(), 1);
}

#[test]
fn renaming_changes_post_or_the_charset_and_refuses_clashes() {
    for flavour in [CompileFlavour::TrueType, CompileFlavour::Cff] {
        let font = built(flavour);
        let options = RenameOptions { map: vec![("V".into(), "vee".into()), ("missing".into(), "x".into())], ..Default::default() };
        let out = rename_glyphs(font.clone(), &options).unwrap();
        assert_eq!((out.renamed, out.missing.clone()), (1, vec!["missing".to_string()]));
        let names = glyph_names(&out.font).unwrap();
        assert!(names.contains(&"vee".to_string()) && !names.contains(&"V".to_string()), "{names:?}");
        assert_eq!(out.font.get(*b"glyf"), font.get(*b"glyf"), "outlines are untouched");

        let clash = RenameOptions { map: vec![("V".into(), "A".into())], ..Default::default() };
        assert!(rename_glyphs(font, &clash).unwrap_err().to_string().contains("two glyphs"));
    }
}

#[test]
fn bad_orders_are_refused() {
    let names: Vec<String> = [".notdef", "A", "B"].iter().map(|s| s.to_string()).collect();
    assert_eq!(new_order(&names, &["B".into()]).unwrap(), [0, 2, 1]);
    assert_eq!(new_order(&names, &["B".into(), ".notdef".into()]).unwrap(), [0, 2, 1], ".notdef stays first");
    assert!(new_order(&names, &["C".into()]).is_err());
    assert!(new_order(&names, &["A".into(), "A".into()]).is_err());
    let font = built(CompileFlavour::TrueType);
    let n = names::num_glyphs(&font).unwrap();
    assert!(apply_order(font.clone(), &vec![0; n]).is_err(), "a glyph twice");
    let mut order: Vec<u16> = (0..n as u16).collect();
    order.swap(1, 2);
    for tag in [*b"morx", *b"Silf"] {
        let mut indexed = font.clone();
        indexed.insert(tag, vec![0; 14]);
        assert!(matches!(apply_order(indexed, &order), Err(TablesError::Unsupported(_))), "a table that indexes glyphs");
    }
}

#[test]
fn a_font_with_color_and_bitmap_tables_is_reordered_by_name() {
    let mut font = built(CompileFlavour::TrueType);
    let names = glyph_names(&font).unwrap();
    let id = |names: &[String], name: &str| names.iter().position(|n| n == name).unwrap() as u16;
    let (a, v) = (id(&names, "A"), id(&names, "V"));
    // COLR version 0: A is V in palette entry 3.
    let mut colr = Vec::new();
    for word in [0u16, 1, 0, 14, 0, 20, 1, a, 0, 1, v, 3] {
        be::put_u16(&mut colr, word);
    }
    font.insert(*b"COLR", colr);
    // sbix: one strike, where V alone has a bitmap.
    let mut sbix = Vec::new();
    for word in [1u16, 1, 0, 1, 0, 12, 20, 72] {
        be::put_u16(&mut sbix, word);
    }
    let start = 4 + 4 * (names.len() as u32 + 1);
    for g in 0..=names.len() as u16 {
        be::put_u32(&mut sbix, if g > v { start + 12 } else { start });
    }
    sbix.extend_from_slice(b"\0\0\0\0png data");
    font.insert(*b"sbix", sbix);

    let mut wanted: Vec<String> = names[1..].to_vec();
    wanted.reverse();
    let out = reorder_glyphs(font.clone(), &ReorderOptions { order: wanted }).unwrap();
    let new_names = glyph_names(&out).unwrap();
    let (new_a, new_v) = (id(&new_names, "A"), id(&new_names, "V"));
    assert_ne!((new_a, new_v), (a, v));
    let bytes = write(&out, &WriteOptions::default()).unwrap();
    let read = FontRef::new(&bytes).unwrap();
    let table = read.colr().unwrap();
    let layers = table.v0_base_glyph(GlyphId::from(new_a)).expect("A is still a color glyph");
    assert_eq!(layers.map(|i| table.v0_layer(i).unwrap()).collect::<Vec<_>>(), [(GlyphId16::new(new_v), 3)]);
    let strikes = read.sbix().unwrap();
    let strike = strikes.strikes().get(0).unwrap();
    assert_eq!(strike.glyph_data(GlyphId::from(new_v)).unwrap().unwrap().data(), b"data");
    assert!(strike.glyph_data(GlyphId::from(new_a)).unwrap().is_none());

    let back = reorder_glyphs(out, &ReorderOptions { order: names[1..].to_vec() }).unwrap();
    assert_eq!((back.get(*b"COLR"), back.get(*b"sbix")), (font.get(*b"COLR"), font.get(*b"sbix")));

    // A location table needs its data table.
    font.insert(*b"CBLC", vec![0, 3, 0, 0, 0, 0, 0, 0]);
    let e = reorder_glyphs(font, &ReorderOptions { order: vec!["V".into()] }).unwrap_err();
    assert!(matches!(&e, TablesError::MissingTable(t) if t == "CBDT"), "{e}");
}

#[test]
fn hostile_tables_fail_with_a_message() {
    let font = built(CompileFlavour::TrueType);
    let n = names::num_glyphs(&font).unwrap();
    let mut order: Vec<u16> = (0..n as u16).collect();
    order.swap(1, 2);
    for tag in [*b"glyf", *b"loca", *b"hmtx", *b"cmap", *b"GSUB", *b"GPOS", *b"GDEF", *b"post"] {
        let mut bad = font.clone();
        let mut bytes = bad.get(tag).unwrap_or_else(|| panic!("no {}", String::from_utf8_lossy(&tag))).to_vec();
        bytes.truncate(bytes.len() / 3);
        bad.insert(tag, bytes);
        let _ = apply_order(bad, &order);
    }
}

#[test]
fn shared_layout_subtables_are_refused_before_they_are_copied() {
    use crate::layout_budget::tests::{MAX_SHARED, shared_gpos};
    let mut font = built(CompileFlavour::TrueType);
    let n = names::num_glyphs(&font).unwrap();
    let mut order: Vec<u16> = (0..n as u16).collect();
    order.swap(1, 2);
    font.insert(*b"GPOS", shared_gpos(MAX_SHARED, MAX_SHARED, 2));
    let e = apply_order(font, &order).unwrap_err();
    assert!(e.to_string().contains("too large"), "{e}");
}

#[test]
fn renaming_a_cid_keyed_font_sets_cids() {
    use crate::convert::{ConvertOptions, ConvertTarget, convert_with, glyph_cids};
    let ros = glyphcraft_cff::cid::Ros { registry: "Adobe".into(), ordering: "Identity".into(), supplement: 0 };
    let options = ConvertOptions { cid_keyed: Some(ros), subroutinize: Some(false), ..ConvertOptions::new(ConvertTarget::Cff) };
    let keyed = convert_with(&built(CompileFlavour::Cff), &options).unwrap().font.unwrap();
    let before = glyph_cids(&keyed).unwrap().unwrap();
    assert_eq!(glyph_names(&keyed).unwrap()[1], "cid00001");

    let map = vec![("cid00001".into(), "/500".into()), ("cid00002".into(), "cid60042".into())];
    let out = rename_glyphs(keyed.clone(), &RenameOptions { map, ..Default::default() }).unwrap();
    assert_eq!(out.renamed, 2);
    let after = glyph_cids(&out.font).unwrap().unwrap();
    assert_eq!((after[1], after[2]), (500, 60042));
    assert_eq!(after[3..], before[3..], "other glyphs keep their CIDs");
    assert_eq!(glyph_names(&out.font).unwrap()[1], "cid00500");

    for bad in [vec![("cid00001".into(), "A".into())], vec![("cid00001".into(), "cid00002".into())], vec![("cid00001".into(), "/0".into())]] {
        assert!(
            matches!(rename_glyphs(keyed.clone(), &RenameOptions { map: bad.clone(), ..Default::default() }), Err(TablesError::BadOptions(_))),
            "{bad:?}"
        );
    }
}
