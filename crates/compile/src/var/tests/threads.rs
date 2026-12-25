//! The per-glyph stages give the same fonts, errors and refusals on any number of threads.

use glyphcraft_model::PerAxis;
use std::rc::Rc;

use super::*;
use crate::outline::{CurveMode, Settings, prepare};
use crate::var::interpolatable::compile_masters;
use crate::{CompileError, MAX_EXPANDED_ELEMENTS, compile, parallel, stop};

/// [`two_masters`] with 120 more glyphs, so that every stage has work for several threads, curves
/// to convert, overlaps to remove and a node on an interpolation curve.
fn many() -> Font {
    let mut f = two_masters();
    let more = (0..120u32).map(|i| {
        let w = f64::from(100 + i);
        let drawn = |x: f64| vec![bowl(w + x), rect(60.0 + x), scaled("a", 0.5)];
        Arc::new(glyph(&format!("g{i}"), 0x4E00 + i, vec![layer("thin", 300.0, drawn(0.0)), layer("black", 500.0, drawn(90.0))]))
    });
    let all = f.glyphs.iter().cloned().chain(more).collect();
    f.glyphs = GlyphTable::from_glyphs(all);
    let mut a = f.glyph_mut("a").unwrap();
    a.layers[0].shapes = vec![curved(100.0, Some(HoiCurve::Point { x: 450.0, y: -120.0 }))];
    a.layers[1].shapes = vec![curved(300.0, None)];
    drop(a);
    Arc::make_mut(&mut f.instances).push(Instance { name: "Medium".into(), location: PerAxis::as_read(vec![500.0]), ..Instance::default() });
    f
}

/// Every font the compiler makes of `font`, as bytes.
fn built(font: &Font) -> Vec<(Vec<u8>, Vec<String>)> {
    let options = Options::default();
    let mut out = Vec::new();
    for target in [font.default_target().unwrap(), glyphcraft_model::Target::Instance(0)] {
        for flavour in [Flavour::TrueType, Flavour::Cff] {
            let done = compile(font, &target, flavour, &options).unwrap();
            out.push((done.bytes, done.warnings));
        }
    }
    for flavour in [VarFlavour::TrueType, VarFlavour::Cff2] {
        let var = VariableOptions { flavour, ..VariableOptions::default() };
        let done = compile_variable(font, None, &options, &var).unwrap().compiled;
        out.push((done.bytes, done.warnings));
    }
    for flavour in [Flavour::TrueType, Flavour::Cff] {
        let masters = compile_masters(font, flavour, &options).unwrap();
        out.extend(masters.into_iter().map(|m| (m.compiled.bytes, m.compiled.warnings)));
    }
    out
}

#[test]
fn one_and_eight_threads_give_the_same_fonts() {
    let f = many();
    let (one, eight) = (parallel::with(1, || built(&f)), parallel::with(8, || built(&f)));
    assert_eq!(one.len(), eight.len());
    for (i, (a, b)) in one.iter().zip(&eight).enumerate() {
        assert!(a.0 == b.0, "the bytes of font {i} differ");
        assert_eq!(a.1, b.1, "the warnings of font {i} differ");
    }
}

#[test]
fn the_first_of_two_bad_glyphs_is_named_on_any_number_of_threads() {
    let mut f = many();
    for name in ["g30", "g31"] {
        for layer in &mut f.glyph_mut(name).unwrap().layers {
            layer.shapes = vec![rect(20_000.0)];
        }
    }
    let errors = |threads: usize| {
        let options = Options { threads, ..Options::default() };
        let fixed = compile(&f, &f.default_target().unwrap(), Flavour::TrueType, &options).unwrap_err();
        let variable = compile_variable(&f, None, &options, &VariableOptions::default()).unwrap_err();
        (fixed.to_string(), variable.to_string())
    };
    let one = errors(1);
    assert!(one.0.contains("`g30`") && one.1.contains("`g30`"), "{one:?}");
    assert_eq!(one, errors(8));
}

#[test]
fn a_stopped_compile_is_cancelled_on_any_number_of_threads() {
    let f = many();
    for threads in [1, 8] {
        let options = Options { threads, ..Options::default() };
        let ask: stop::Ask = Rc::new(|| true);
        let (fixed, variable) = stop::with(Some(ask), || {
            let fixed = compile(&f, &f.default_target().unwrap(), Flavour::TrueType, &options);
            (fixed, compile_variable(&f, None, &options, &VariableOptions::default()))
        });
        assert!(matches!(fixed, Err(CompileError::Cancelled)), "{fixed:?}");
        assert!(matches!(variable, Err(CompileError::Cancelled)));
    }
}

#[test]
fn the_decomposition_budget_refuses_the_same_glyph_on_any_number_of_threads() {
    let f = many();
    let glyphs = crate::drawing::resolve(&f, &f.default_target().unwrap()).unwrap().glyphs;
    // For CFF every composite is drawn in, so the budget runs out part way through the glyphs.
    let settings = |max_expanded| Settings {
        flavour: Flavour::Cff,
        tolerance: 1.0,
        keep_direction: false,
        curves: CurveMode::Cu2Qu,
        drop_implied: true,
        max_expanded,
        remove_overlap: true,
        overlapping: crate::overlapping::OverlappingComponents::Leave,
        overlap_time_limit: glyphcraft_pathops::TIME_LIMIT,
        single_precision: false,
    };
    let refused = |threads| parallel::with(threads, || prepare(&glyphs, &settings(200), &mut Vec::new())).unwrap_err().to_string();
    assert_eq!(refused(1), refused(8));
    assert!(prepare(&glyphs, &settings(MAX_EXPANDED_ELEMENTS), &mut Vec::new()).is_ok());
}
