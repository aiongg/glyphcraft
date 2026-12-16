//! `CFF2` fonts merged, on two variable weight fonts compiled in code with `CFF2` outlines. The
//! rule the tests hold the merge to, as for TrueType variable fonts: instancing the merged font
//! at a location gives what merging the instances of the inputs at that location gives.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::BTreeMap;

use glyphcraft_compile::var::VarFlavour;
use read_fonts::ps::cff::CffFontRef;
use read_fonts::types::{Fixed, GlyphId};
use read_fonts::{FontRef, TableProvider};

use super::var_tests::{at, kerning, one_in, pair, two_in};
use super::*;
use crate::reorder::glyph_names;
use crate::sfnt::{WriteOptions, write};

#[derive(Default)]
struct Recorder(Vec<String>);

impl read_fonts::ps::cs::CommandSink for Recorder {
    fn move_to(&mut self, x: Fixed, y: Fixed) {
        self.0.push(format!("M{} {}", x.to_f64(), y.to_f64()));
    }
    fn line_to(&mut self, x: Fixed, y: Fixed) {
        self.0.push(format!("L{} {}", x.to_f64(), y.to_f64()));
    }
    fn curve_to(&mut self, cx0: Fixed, cy0: Fixed, cx1: Fixed, cy1: Fixed, x: Fixed, y: Fixed) {
        self.0.push(format!("C{} {} {} {} {} {}", cx0.to_f64(), cy0.to_f64(), cx1.to_f64(), cy1.to_f64(), x.to_f64(), y.to_f64()));
    }
    fn close(&mut self) {
        self.0.push("Z".into());
    }
}

/// Per glyph name: the default outline as drawing commands, and the advance.
fn outlines(font: &SfntFont) -> BTreeMap<String, (Vec<String>, u16)> {
    let names = glyph_names(font).unwrap();
    let table = font.get(*b"CFF2").or_else(|| font.get(*b"CFF ")).expect("CFF outlines");
    let cff = CffFontRef::new(table, 0, None).unwrap();
    let bytes = write(font, &WriteOptions::default()).unwrap();
    let hmtx = FontRef::new(&bytes).unwrap().hmtx().unwrap();
    let mut out = BTreeMap::new();
    for (g, name) in names.iter().enumerate() {
        let gid = GlyphId::new(g as u32);
        let subfont = cff.subfont(cff.subfont_index(gid).unwrap_or(0), &[]).unwrap();
        let mut rec = Recorder::default();
        cff.evaluate_charstring(&subfont, gid, &[], &mut rec).unwrap();
        out.insert(name.clone(), (rec.0, hmtx.advance(gid).unwrap_or_default()));
    }
    out
}

#[test]
fn instancing_the_merged_cff2_font_equals_merging_the_instances() {
    let (one, two) = (one_in(VarFlavour::Cff2), two_in(VarFlavour::Cff2));
    assert!(one.get(*b"CFF2").is_some() && two.get(*b"CFF2").is_some());
    let report = merge_with_report(&[one.clone(), two.clone()], &MergeOptions::default()).unwrap();
    let merged = report.font;
    assert_eq!(merged.flavour, Flavour::Cff);
    for tag in [b"CFF2", b"fvar", b"HVAR", b"GDEF", b"GPOS"] {
        assert!(merged.get(*tag).is_some(), "the merged font has no {}", tag_str(*tag));
    }
    assert!(merged.get(*b"glyf").is_none() && merged.get(*b"gvar").is_none() && merged.get(*b"CFF ").is_none());
    assert!(report.warnings.iter().all(|w| !w.contains("variable") && !w.contains("CFF2")), "{:?}", report.warnings);

    // Font two's Font DICT follows font one's, its Private DICT's vsindex moved past font
    // one's part of the joined store.
    let n = glyph_names(&merged).unwrap().len();
    let table = crate::reorder::cff2::parse(merged.get(*b"CFF2").unwrap(), n).unwrap();
    assert_eq!(table.font_dict_count(), 2);
    let one_cff2 = crate::reorder::cff2::parse(one.get(*b"CFF2").unwrap(), glyph_names(&one).unwrap().len()).unwrap();
    let one_parts = crate::subset::var::store::Store::read(*b"CFF2", one_cff2.vstore().unwrap()).unwrap().region_counts().len();
    assert_eq!(table.private_vsindex(1).unwrap(), one_parts);

    for wght in [100.0, 300.0, 500.0, 650.0, 900.0] {
        let instanced = at(&merged, wght);
        let (a, b) = (at(&one, wght), at(&two, wght));
        assert!(a.get(*b"CFF2").is_some(), "the instances stay CFF2, so the static CFF2 merge is tested too");
        let separately = merge(&[a, b], &MergeOptions::default()).unwrap();
        assert_eq!(outlines(&instanced), outlines(&separately), "outlines and advances at wght {wght}");
        assert_eq!(kerning(&instanced), kerning(&separately), "kerning at wght {wght}");
    }
    let (thin, black) = (kerning(&at(&merged, 100.0)), kerning(&at(&merged, 900.0)));
    assert_eq!((pair(&thin, "a", "o"), pair(&black, "a", "o")), (-40, -80));
    assert_eq!((pair(&thin, "b", "c"), pair(&black, "b", "c")), (-20, -100));
    // `c`'s intermediate master: its own region list survives the joined store.
    assert_eq!(outlines(&at(&merged, 500.0))["c"].1, 450);
    let thin_one = outlines(&at(&one, 100.0));
    let thin_merged = outlines(&at(&merged, 100.0));
    assert_eq!(thin_merged["a"], thin_one["a"]);
}

#[test]
fn cff2_fonts_do_not_merge_with_other_outlines_or_cff_options() {
    let cff2 = one_in(VarFlavour::Cff2);
    let tt = two_in(VarFlavour::TrueType);
    let e = merge(&[cff2.clone(), tt], &MergeOptions::default()).unwrap_err().to_string();
    assert!(e.contains("CFF2") && e.contains("TrueType"), "{e}");
    let e = merge(&[cff2.clone(), two_in(VarFlavour::Cff2)], &MergeOptions { ps_name: Some("X".into()), ..MergeOptions::default() })
        .unwrap_err()
        .to_string();
    assert!(e.contains("CFF2 outlines"), "{e}");
}
