#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_compile::math as source;
use glyphcraft_compile::{Compiled, Flavour, Options, compile};
use glyphcraft_model::plist::{Dict, Value};
use glyphcraft_model::{Anchor, Font, Path, Shape};
use skrifa::raw::types::Tag;
use skrifa::raw::{FontData, FontRead, FontRef};
use write_fonts::tables::layout::builders::CoverageTableBuilder;
use write_fonts::tables::layout::{DeviceOrVariationIndex, VariationIndex};
use write_fonts::tables::math as w;
use write_fonts::types::{FWord, GlyphId16, UfWord};

use super::*;

/// An italic `f` with math metrics, and an integral that is an extended shape with a larger size
/// and a three-part assembly whose top part has an italic correction.
pub(crate) fn math_font() -> Font {
    let mut f = Font::new("Math Sans");
    for (name, cps, width, (x0, y0, x1, y1)) in [
        ("f", vec![0x66], 500.0, (50.0, 0.0, 450.0, 700.0)),
        ("integral", vec![0x222B], 500.0, (100.0, -200.0, 400.0, 800.0)),
        ("integral.size1", vec![], 500.0, (100.0, -400.0, 400.0, 1200.0)),
        ("integral.bot", vec![], 400.0, (0.0, 0.0, 300.0, 500.0)),
        ("integral.ext", vec![], 400.0, (0.0, 0.0, 300.0, 200.0)),
        ("integral.top", vec![], 400.0, (0.0, 0.0, 300.0, 500.0)),
        ("arrow", vec![0x2192], 800.0, (0.0, 0.0, 800.0, 400.0)),
        ("arrow.long", vec![], 1200.0, (0.0, 0.0, 1200.0, 400.0)),
    ] {
        let _ = f.remove_glyph(name);
        f.add_glyph(name, cps, width).unwrap();
        f.glyph_mut(name).unwrap().layers[0].shapes.push(Shape::Path(Path::rect(x0, y0, x1, y1)));
    }
    {
        let mut g = f.glyph_mut("f").unwrap();
        let anchors = &mut g.layers[0].anchors;
        anchors.push(Anchor::new(source::ITALIC_ANCHOR, 550.0, 700.0));
        anchors.push(Anchor::new(source::TOP_ACCENT_ANCHOR, 250.0, 700.0));
        anchors.push(Anchor::new("math.tr2", 520.0, 500.0));
        anchors.push(Anchor::new("math.tr1", 510.0, 100.0));
        anchors.push(Anchor::new("math.bl1", 30.0, -50.0));
    }
    // The glyph data gives U+2192 another production name; the reader names glyphs as the font does.
    for name in ["arrow", "arrow.long"] {
        f.glyph_mut(name).unwrap().info.production = Some(name.into());
    }
    f.glyph_mut("integral.top").unwrap().layers[0].anchors.push(Anchor::new(source::ITALIC_ANCHOR, 430.0, 500.0));
    {
        let mut g = f.glyph_mut("integral").unwrap();
        g.info.user_data.0.insert(source::EXTENDED_SHAPE_KEY, Value::Bool(true));
        let v = source::GlyphVariants {
            v_variants: vec!["integral".into(), "integral.size1".into()],
            v_assembly: vec![
                source::Part { glyph: "integral.bot".into(), flags: 0, start: 0.0, end: 100.0 },
                source::Part { glyph: "integral.ext".into(), flags: 1, start: 100.0, end: 100.0 },
                source::Part { glyph: "integral.top".into(), flags: 0, start: 100.0, end: 0.0 },
            ],
            ..Default::default()
        };
        g.info.user_data.0.insert(source::VARIANTS_KEY, v.to_plist());
    }
    {
        let mut g = f.glyph_mut("arrow").unwrap();
        let v = source::GlyphVariants { h_variants: vec!["arrow".into(), "arrow.long".into()], ..Default::default() };
        g.info.user_data.0.insert(source::VARIANTS_KEY, v.to_plist());
    }
    let mut constants = Dict::new();
    for (name, v) in
        [("ScriptPercentScaleDown", 70.0), ("AxisHeight", 250.4), ("DisplayOperatorMinHeight", 1300.0), (source::MIN_CONNECTOR_OVERLAP, 20.0)]
    {
        constants.insert(name, source::number_value(v));
    }
    Arc::make_mut(&mut f.masters)[0].user_data.0.insert(source::CONSTANTS_KEY, Value::Dict(constants));
    f
}

fn math_table(out: &Compiled) -> Vec<u8> {
    FontRef::new(&out.bytes).unwrap().table_data(Tag::new(b"MATH")).unwrap().as_bytes().to_vec()
}

fn anchor(f: &Font, glyph: &str, name: &str) -> Option<(f64, f64)> {
    f.glyph(glyph).unwrap().layers[0].anchors.iter().find(|a| a.name == name).map(|a| (a.x, a.y))
}

#[test]
fn a_math_font_opens_with_its_math_data_and_exports_the_same_table() {
    for flavour in [Flavour::TrueType, Flavour::Cff] {
        let original = math_font();
        let out = compile(&original, &original.default_target().unwrap(), flavour, &Options::default()).unwrap();
        let d = crate::decompile(&out.bytes, None).unwrap();
        assert!(!d.warnings.iter().any(|w| w.contains("MATH")), "{:?}", d.warnings);
        let f = d.font;

        let master = f.default_master().unwrap();
        let constants = master.user_data.get(CONSTANTS_KEY).and_then(Value::as_dict).unwrap();
        let read: Vec<(String, f64)> = constants.entries.iter().map(|(k, v)| (k.as_str().to_string(), source::number(v).unwrap())).collect();
        let want =
            [("ScriptPercentScaleDown", 70.0), ("DisplayOperatorMinHeight", 1300.0), ("AxisHeight", 250.0), (source::MIN_CONNECTOR_OVERLAP, 20.0)];
        assert_eq!(read.len(), want.len(), "{read:?}");
        assert!(want.iter().all(|(k, v)| read.contains(&(k.to_string(), *v))), "{read:?}");

        // The compiler adds an extended shape's variants to the extended shapes.
        for name in ["integral", "integral.size1"] {
            assert!(f.glyph(name).unwrap().info.user_data.get(EXTENDED_SHAPE_KEY).is_some(), "{name}");
        }
        assert!(f.glyph("f").unwrap().info.user_data.get(EXTENDED_SHAPE_KEY).is_none());
        let stored = source::stored_variants(&f, &f.masters[0].id, "integral");
        assert_eq!(stored.v_variants, ["integral", "integral.size1"]);
        assert_eq!(stored.v_assembly, source::stored_variants(&original, &original.masters[0].id, "integral").v_assembly);
        assert_eq!(source::stored_variants(&f, &f.masters[0].id, "arrow").h_variants, ["arrow", "arrow.long"]);

        assert_eq!(anchor(&f, "f", "math.ic").map(|a| a.0), Some(550.0));
        assert_eq!(anchor(&f, "f", "math.ta").map(|a| a.0), Some(250.0));
        assert_eq!(anchor(&f, "f", "math.tr1"), Some((510.0, 100.0)));
        assert_eq!(anchor(&f, "f", "math.tr2").map(|a| a.0), Some(520.0));
        assert_eq!(anchor(&f, "f", "math.bl1").map(|a| a.0), Some(30.0));
        // The assembly's italic correction is on its last part, as the compiler reads it.
        assert_eq!(anchor(&f, "integral.top", "math.ic").map(|a| a.0), Some(430.0));
        assert!(anchor(&f, "integral.bot", "math.ic").is_none());

        let again = compile(&f, &f.default_target().unwrap(), flavour, &Options::default()).unwrap();
        assert_eq!(math_table(&again), math_table(&out), "{flavour:?}");
    }
}

#[test]
fn the_reader_and_the_compiler_use_the_same_names() {
    assert_eq!(CONSTANT_NAMES, source::CONSTANT_NAMES);
    assert_eq!([CONSTANTS_KEY, VARIANTS_KEY, EXTENDED_SHAPE_KEY], [source::CONSTANTS_KEY, source::VARIANTS_KEY, source::EXTENDED_SHAPE_KEY]);
    assert_eq!(
        [ITALIC_ANCHOR, TOP_ACCENT_ANCHOR, MIN_CONNECTOR_OVERLAP],
        [source::ITALIC_ANCHOR, source::TOP_ACCENT_ANCHOR, source::MIN_CONNECTOR_OVERLAP]
    );
    for (side, (prefix, _)) in SIDES.iter().zip(source::KERN_SIDES) {
        assert_eq!(side.prefix, prefix);
    }
    assert_eq!([MAX_VARIANTS, MAX_PARTS, MAX_KERN_POINTS], [source::MAX_VARIANTS, source::MAX_PARTS, source::MAX_KERN_POINTS]);
}

#[test]
fn a_coverage_list_with_65535_glyphs_is_capped_with_a_warning() {
    // The extended shape coverage has no value array, so one range covers all 65,535 glyphs and
    // the table stays within 16-bit offsets.
    let count = 65_535usize;
    let coverage = CoverageTableBuilder::from_glyphs((0..count).map(|g| GlyphId16::new(u16::try_from(g).unwrap())).collect()).build();
    let info = w::MathGlyphInfo::new(None, None, Some(coverage), None);
    let table = w::Math::new(w::MathConstants::default(), info, w::MathVariants::new(UfWord::new(0), None, None, vec![], vec![]));
    let bytes = write_fonts::dump_table(&table).unwrap();
    let math = Math::read(FontData::new(&bytes)).unwrap();

    let names: Vec<String> = (0..count).map(|i| format!("g{i}")).collect();
    let widths = vec![500.0; count];
    let top = |_: usize| 700.0;
    let glyphs = Glyphs { names: &names, widths: &widths, top: &top };
    let mut warnings = Vec::new();
    let read = read(&math, &glyphs, &mut warnings);
    assert_eq!(read.glyphs.len(), MAX_ENTRIES);
    assert!(read.glyphs.values().all(|g| g.extended));
    assert!(warnings.iter().any(|w| w.contains("65535") && w.contains(&MAX_ENTRIES.to_string())), "{warnings:?}");
}

#[test]
fn a_variation_value_keeps_its_default_and_warns() {
    let record = w::MathValueRecord::new(FWord::new(300), Some(DeviceOrVariationIndex::VariationIndex(VariationIndex::new(0, 0))));
    let constants = w::MathConstants { axis_height: record, ..Default::default() };
    let table =
        w::Math::new(constants, w::MathGlyphInfo::new(None, None, None, None), w::MathVariants::new(UfWord::new(0), None, None, vec![], vec![]));
    let bytes = write_fonts::dump_table(&table).unwrap();
    let math = Math::read(FontData::new(&bytes)).unwrap();
    let names = vec![".notdef".to_string()];
    let top = |_: usize| 0.0;
    let glyphs = Glyphs { names: &names, widths: &[0.0], top: &top };
    let mut warnings = Vec::new();
    let read = read(&math, &glyphs, &mut warnings);
    assert_eq!(read.constants, [("AxisHeight", 300.0)]);
    assert!(warnings.iter().any(|w| w.contains("device or variation tables")), "{warnings:?}");
}
