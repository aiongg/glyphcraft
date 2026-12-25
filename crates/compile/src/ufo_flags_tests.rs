// Tests may unwrap and index, unlike shipped code.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_model::plist::{Dict, Value};
use glyphcraft_model::{Component, Font, Path, Shape};
use read_fonts::tables::glyf::{CompositeGlyphFlags, Glyph as RawGlyph};
use read_fonts::types::GlyphId;
use read_fonts::{FontRef, TableProvider};

use super::*;
use crate::{Compiled, Options, compile_ttf};

/// `A` (advance 620) and `C`, a composite of two `A`s: `c-1` raised by 30 units, then `c-2` in
/// place; both could give `C` its metrics. `C` states the component flags `libs` lists (by
/// identifier) and, when `overlap`, the glyph's overlap flag.
fn font(width: f64, libs: &[(&str, &str, bool)], overlap: bool) -> Font {
    let mut f = Font::new("Flag Sans");
    {
        let mut a = f.glyph_mut("A").unwrap();
        a.layers[0].width = 620.0;
        a.layers[0].shapes.push(Shape::Path(Path::rect(60.0, 0.0, 560.0, 700.0)));
    }
    let mut c = f.glyph_mut("C").unwrap();
    let l = &mut c.layers[0];
    l.width = width;
    l.shapes.clear();
    for (id, y) in [("c-1", 30.0), ("c-2", 0.0)] {
        let mut comp = Component::new("A", 0.0, y);
        comp.info.identifier = Some(id.into());
        l.shapes.push(Shape::Component(comp));
    }
    let mut object_libs = Dict::new();
    for (id, key, value) in libs {
        let mut entry = object_libs.get(id).and_then(|v| v.as_dict()).cloned().unwrap_or_default();
        entry.insert(*key, Value::Bool(*value));
        object_libs.insert(*id, Value::Dict(entry));
    }
    if !object_libs.is_empty() {
        l.info.user_data.0.insert(OBJECT_LIBS, Value::Dict(object_libs));
    }
    if overlap {
        l.info.user_data.0.insert(OVERLAP, Value::Bool(true));
    }
    drop(c);
    f
}

/// Each component's flags in `C` as written.
fn flags(out: &Compiled) -> Vec<CompositeGlyphFlags> {
    let font = FontRef::new(&out.bytes).unwrap();
    let gid = GlyphId::new(out.glyph_order.iter().position(|n| n == "C").unwrap() as u32);
    let glyph = font.loca(None).unwrap().get_glyf(gid, &font.glyf().unwrap()).unwrap();
    let Some(RawGlyph::Composite(c)) = glyph else { panic!("C is a composite") };
    c.components().map(|c| c.flags).collect()
}

fn has(flags: &[CompositeGlyphFlags], flag: CompositeGlyphFlags) -> Vec<bool> {
    flags.iter().map(|f| f.contains(flag)).collect()
}

/// `C` stays a composite although its components overlap, with the flags the source gives it.
fn compile(f: &Font) -> Compiled {
    let components = crate::components_opt::ComponentOptions { leave_overlapping: true, ..Default::default() };
    compile_ttf(f, &Options { components, ..Options::default() }).unwrap()
}

#[test]
fn without_keys_the_flags_are_as_before() {
    let out = compile(&font(620.0, &[], false));
    let f = flags(&out);
    assert_eq!(has(&f, CompositeGlyphFlags::ROUND_XY_TO_GRID), [true, true]);
    assert_eq!(has(&f, CompositeGlyphFlags::USE_MY_METRICS), [true, false], "the first that fits");
    assert_eq!(has(&f, CompositeGlyphFlags::OVERLAP_COMPOUND), [false, false]);
}

#[test]
fn round_offset_to_grid_false_clears_the_flag_on_that_component() {
    let out = compile(&font(620.0, &[("c-1", ROUND_OFFSET_TO_GRID, false)], false));
    assert_eq!(has(&flags(&out), CompositeGlyphFlags::ROUND_XY_TO_GRID), [false, true]);
}

#[test]
fn use_my_metrics_lands_on_the_component_the_source_marks() {
    let out = compile(&font(620.0, &[("c-2", USE_MY_METRICS, true)], false));
    assert_eq!(has(&flags(&out), CompositeGlyphFlags::USE_MY_METRICS), [false, true], "no automatic choice besides it");
    assert!(out.warnings.iter().all(|w| !w.contains("advances differ")), "{:?}", out.warnings);
    // Of two marked components, the first takes it.
    let out = compile(&font(620.0, &[("c-1", USE_MY_METRICS, true), ("c-2", USE_MY_METRICS, true)], false));
    assert_eq!(has(&flags(&out), CompositeGlyphFlags::USE_MY_METRICS), [true, false]);
    // False on one component turns the automatic choice off for all of them, as in ufo2ft's
    // `test_set_composite_flags_metrics_no_id` (tests/instructionCompiler_test.py, MIT License).
    for id in ["c-1", "c-2"] {
        let out = compile(&font(620.0, &[(id, USE_MY_METRICS, false)], false));
        assert_eq!(has(&flags(&out), CompositeGlyphFlags::USE_MY_METRICS), [false, false], "{id}");
    }
}

#[test]
fn use_my_metrics_on_a_component_of_another_advance_is_written_with_a_warning() {
    let out = compile(&font(700.0, &[("c-1", USE_MY_METRICS, true)], false));
    assert_eq!(has(&flags(&out), CompositeGlyphFlags::USE_MY_METRICS), [true, false]);
    assert!(out.warnings.iter().any(|w| w.contains("`C`") && w.contains("advances differ")), "{:?}", out.warnings);
}

#[test]
fn the_overlap_key_marks_the_first_component() {
    let out = compile(&font(620.0, &[], true));
    assert_eq!(has(&flags(&out), CompositeGlyphFlags::OVERLAP_COMPOUND), [true, false]);
    // A component's entry marks the glyph too; the flag still goes on the first component.
    let out = compile(&font(620.0, &[("c-2", OVERLAP, true)], false));
    assert_eq!(has(&flags(&out), CompositeGlyphFlags::OVERLAP_COMPOUND), [true, false]);
}

#[test]
fn flags_are_read_by_identifier() {
    let mut data = UserData::default();
    let mut entry = Dict::new();
    entry.insert(ROUND_OFFSET_TO_GRID, Value::Bool(false));
    let mut libs = Dict::new();
    libs.insert("x", Value::Dict(entry));
    data.0.insert(OBJECT_LIBS, Value::Dict(libs));
    assert_eq!(component_flags(&data, Some("x")), (Some(false), None));
    assert_eq!(component_flags(&data, Some("y")), (None, None));
    assert_eq!(component_flags(&data, None), (None, None));
    let flags = GlyphFlags { components: vec![("A".into(), Stated { round_to_grid: Some(false), use_my_metrics: None })], overlap: false };
    assert!(flags.for_components(&["A"]).is_some());
    assert!(flags.for_components(&["B"]).is_none(), "another base: the components were changed on the way");
    assert!(flags.for_components(&["A", "A"]).is_none());
}
