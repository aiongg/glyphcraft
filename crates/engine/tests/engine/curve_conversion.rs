//! `outlines.convertCurves` on master UFOs and on a compiled font, against the cases of fontTools'
//! `cu2qu` and `qu2cu` test suites. Every case has a name, and one report lists all that fail.
//!
//! The cases are ported from fontTools (<https://github.com/fonttools/fonttools>, at the commit
//! pinned in xtask/corpus.toml): `Tests/cu2qu/ufo_test.py` and `cli_test.py`, and
//! `Tests/qu2cu/qu2cu_cli_test.py`. fontTools is under the MIT License, Copyright (c) 2017 Just van
//! Rossum; its cu2qu and qu2cu under the Apache License 2.0, Copyright 2016 Google Inc. and 2023
//! Behdad Esfahbod. Their UFOs and font are read from `corpus/` (or `GLYPHCRAFT_CORPUS`); without it
//! those cases are skipped, which the test says. The cases named `ours` are our own.
//!
//! Left out: the messages and statistics cu2qu logs, a tolerance given in units or for each input
//! (the command takes one, a fraction of the em, and masters have one em), and running jobs in
//! parallel.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path as FsPath, PathBuf};
use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::io::{SaveFormat, open, save};
use glyphcraft_engine::model::{Component, Font, Layer, Node, NodeKind, Path, Shape};
use serde_json::{Value, json};

use NodeKind::{Curve, Line, OffCurve, QCurve};

type Outcome = Result<(), String>;

/// The UFO `lib` key where cu2qu keeps the curves it left.
const CURVE_TYPE: &str = "com.github.googlei18n.cu2qu.curve_type";

type Case = Box<dyn FnOnce(&FsPath) -> Outcome>;

#[derive(Default)]
struct Cases(Vec<(String, Case)>);

impl Cases {
    /// A case gets an empty folder of its own.
    fn add(&mut self, name: impl Into<String>, case: impl FnOnce(&FsPath) -> Outcome + 'static) {
        self.0.push((name.into(), Box::new(case)));
    }
}

#[test]
fn every_case_of_the_reference_converters_holds() {
    let mut cases = Cases::default();
    small_masters(&mut cases);
    match corpus() {
        Some(tests) => {
            roboto(&mut cases, &tests);
            compiled(&mut cases, &tests);
        }
        None => eprintln!("corpus/fonttools absent: its UFOs and font are skipped (cargo xtask corpus --fetch)"),
    }

    let root = std::env::temp_dir().join(format!("glyphcraft-curve-conversion-{}", std::process::id()));
    let total = cases.0.len();
    let mut names = std::collections::HashSet::new();
    let mut failures = Vec::new();
    for (i, (name, case)) in cases.0.into_iter().enumerate() {
        let dir = root.join(i.to_string());
        std::fs::create_dir_all(&dir).unwrap();
        let outcome = catch_unwind(AssertUnwindSafe(|| case(&dir))).unwrap_or_else(|_| Err("panicked; the message is above".into()));
        if let Err(why) = outcome {
            failures.push(format!("{name}: {why}"));
        }
        assert!(names.insert(name.clone()), "two cases are called {name}");
    }
    let _ = std::fs::remove_dir_all(&root);
    assert!(failures.is_empty(), "{} of {total} cases fail:\n{}", failures.len(), failures.join("\n"));
}

fn equal<T: PartialEq + std::fmt::Debug>(got: T, want: T) -> Outcome {
    if got == want { Ok(()) } else { Err(format!("expected {want:?}, got {got:?}")) }
}

fn ensure(holds: bool, why: impl FnOnce() -> String) -> Outcome {
    if holds { Ok(()) } else { Err(why()) }
}

// ── Running the command ────────────────────────────────────────────────────────────────────────

/// Runs the conversion of `inputs` to quadratic curves into `dir/out` with the options of `more`.
fn run(inputs: &[PathBuf], dir: &FsPath, more: Value) -> Result<Value, String> {
    let out = dir.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let mut params = json!({"inputs": inputs, "to": "quadratic"});
    let map = params.as_object_mut().unwrap();
    if more.get("inPlace").is_none() && more.get("output").is_none() {
        map.insert("outputDir".into(), json!(out));
    }
    map.extend(more.as_object().unwrap().clone());
    Session::new().execute("outlines.convertCurves", &params).map_err(|e| e.to_string())
}

/// The files the command says it wrote.
fn outputs(result: &Value) -> Vec<PathBuf> {
    result["results"].as_array().unwrap().iter().map(|r| PathBuf::from(r["output"].as_str().unwrap())).collect()
}

fn font(path: &FsPath) -> Result<Font, String> {
    open(path, None).map(|(font, _)| font).map_err(|e| format!("{}: {e}", path.display()))
}

/// Runs the conversion and reads what it wrote.
fn converted(inputs: &[PathBuf], dir: &FsPath, more: Value) -> Result<(Value, Vec<Font>), String> {
    let result = run(inputs, dir, more)?;
    let fonts = outputs(&result).iter().map(|p| font(p)).collect::<Result<_, _>>()?;
    Ok((result, fonts))
}

fn changed(result: &Value, input: usize) -> Vec<&str> {
    result["results"][input]["changed"].as_array().unwrap().iter().filter_map(Value::as_str).collect()
}

/// The master layer of a glyph; every font here has one master.
fn layer<'f>(font: &'f Font, glyph: &str) -> &'f Layer {
    let glyph = font.glyph(glyph).unwrap_or_else(|| panic!("no glyph {glyph}"));
    glyph.layers.iter().find(|l| l.is_master_layer()).unwrap()
}

fn contours<'f>(font: &'f Font, glyph: &str) -> Vec<&'f Path> {
    let path = |s: &'f Shape| if let Shape::Path(p) = s { Some(p) } else { None };
    layer(font, glyph).shapes.iter().filter_map(path).collect()
}

type Nodes = Vec<(f64, f64, NodeKind)>;

/// The nodes of every contour of a glyph.
fn nodes(font: &Font, glyph: &str) -> Vec<Nodes> {
    contours(font, glyph).iter().map(|p| p.nodes.iter().map(|n| (n.x, n.y, n.kind)).collect()).collect()
}

fn kinds(font: &Font, glyph: &str) -> Vec<Vec<NodeKind>> {
    nodes(font, glyph).iter().map(|c| c.iter().map(|n| n.2).collect()).collect()
}

/// What cu2qu left in the font's `lib`.
fn record(font: &Font) -> Option<&str> {
    font.masters[0].user_data.get(CURVE_TYPE).and_then(|v| v.as_str())
}

/// How many quadratic segments of the font have each number of off-curve points.
fn spline_lengths(font: &Font) -> BTreeMap<usize, usize> {
    let mut lengths = BTreeMap::new();
    for glyph in font.glyphs.iter() {
        for contour in contours(font, &glyph.name) {
            // From the first on-curve node round to it again.
            let first = contour.nodes.iter().position(Node::on_curve).unwrap();
            let mut offs = 0;
            for node in contour.nodes.iter().cycle().skip(first + 1).take(contour.nodes.len()) {
                match node.kind {
                    OffCurve => offs += 1,
                    QCurve => *lengths.entry(std::mem::take(&mut offs)).or_insert(0) += 1,
                    _ => offs = 0,
                }
            }
        }
    }
    lengths
}

// ── Masters built here ─────────────────────────────────────────────────────────────────────────

fn contour(closed: bool, nodes: &[(f64, f64, NodeKind)]) -> Shape {
    Shape::Path(Path::new(closed, nodes.iter().map(|&(x, y, kind)| Node::new(x, y, kind)).collect()))
}

/// A UFO whose glyph `a` has `a`, and `b` the shapes of `b`; the other glyphs are empty but for
/// `.notdef`.
fn master(dir: &FsPath, name: &str, a: Vec<Shape>, b: Vec<Shape>) -> PathBuf {
    let mut font = Font::new(name);
    for (glyph, shapes) in [("a", a), ("b", b)] {
        font.glyph_mut(glyph).unwrap().layers[0].shapes = shapes;
    }
    let path = dir.join(format!("{name}.ufo"));
    save(&font, &path, SaveFormat::Ufo).unwrap();
    path
}

/// A closed contour of one cubic curve that a single quadratic replaces within a unit.
fn flat() -> Shape {
    contour(true, &[(0.0, 0.0, Line), (0.0, 2.0, OffCurve), (1.0, 3.0, OffCurve), (3.0, 3.0, Curve)])
}

/// A closed quarter round of `size` units.
fn round(size: f64) -> Shape {
    contour(true, &[(0.0, 0.0, Line), (0.0, size * 0.55, OffCurve), (size * 0.45, size, OffCurve), (size, size, Curve)])
}

fn small_masters(cases: &mut Cases) {
    let two_curves = contour(
        true,
        &[(0.0, 0.0, Curve), (1.0, 1.0, OffCurve), (2.0, 2.0, OffCurve), (3.0, 3.0, Curve), (4.0, 4.0, OffCurve), (5.0, 5.0, OffCurve)],
    );
    let one_curve = contour(true, &[(7.0, 7.0, Curve), (8.0, 8.0, OffCurve), (9.0, 9.0, OffCurve)]);
    let line = contour(true, &[(4.0, 4.0, Line), (5.0, 5.0, Line)]);
    let open_line = contour(false, &[(0.0, 0.0, Line), (1.0, 1.0, Line)]);
    let open_curve = contour(false, &[(0.0, 0.0, Line), (1.0, 1.0, OffCurve), (2.0, 2.0, OffCurve), (3.0, 3.0, Curve)]);
    for (name, first, second) in [
        ("cu2qu test_incompatible_glyphs, unequal-length", two_curves, one_curve.clone()),
        ("cu2qu test_incompatible_glyphs, different-segment-types", one_curve, line),
        ("cu2qu test_incompatible_fonts", open_line, open_curve),
    ] {
        cases.add(name, move |dir| {
            let inputs = [master(dir, "One", vec![first], vec![flat()]), master(dir, "Two", vec![second], vec![flat()])];
            let Err(why) = run(&inputs, dir, json!({"interpolatable": true})) else { return Err("converted".into()) };
            ensure(why.contains("masters of a do not have the same contours"), || format!("the error does not name the glyph `a` alone: {why}"))?;
            equal(std::fs::read_dir(dir.join("out")).unwrap().count(), 0)
        });
    }
    cases.add("ours: ignoreErrors leaves a glyph whose masters differ and converts the rest", |dir| {
        let inputs = [master(dir, "One", vec![round(100.0)], vec![round(100.0)]), master(dir, "Two", vec![round(900.0)], vec![round(900.0), flat()])];
        let more = json!({"interpolatable": true, "ignoreErrors": true, "keepDirection": true});
        let (result, fonts) = converted(&inputs, dir, more)?;
        for (i, font) in fonts.iter().enumerate() {
            equal(changed(&result, i), vec!["a"])?;
            equal(result["results"][i]["failed"][0]["glyph"].as_str(), Some("b"))?;
            equal(kinds(font, "b")[0].contains(&Curve), true)?;
            equal(record(font), None)?;
        }
        equal(kinds(&fonts[0], "a"), kinds(&fonts[1], "a"))
    });
    cases.add("cu2qu test_already_quadratic", |dir| {
        let spline = contour(true, &[(0.0, 0.0, Line), (1.0, 1.0, OffCurve), (2.0, 2.0, QCurve)]);
        let (result, fonts) = converted(&[master(dir, "One", vec![spline], Vec::new())], dir, json!({"keepDirection": true}))?;
        equal(changed(&result, 0), Vec::new())?;
        equal(result["results"][0]["segments"].as_u64(), Some(0))?;
        equal(nodes(&fonts[0], "a"), vec![vec![(0.0, 0.0, Line), (1.0, 1.0, OffCurve), (2.0, 2.0, QCurve)]])
    });
    cases.add("cu2qu test_open_paths", |dir| {
        let path = contour(false, &[(0.0, 0.0, Line), (1.0, 1.0, Line), (2.0, 2.0, OffCurve), (3.0, 3.0, OffCurve), (4.0, 4.0, Curve)]);
        let (result, fonts) = converted(&[master(dir, "One", vec![path], Vec::new())], dir, json!({"keepDirection": true}))?;
        equal(changed(&result, 0), vec!["a"])?;
        equal(contours(&fonts[0], "a").iter().map(|p| p.closed).collect::<Vec<_>>(), vec![false])?;
        let nodes = nodes(&fonts[0], "a").remove(0);
        equal((nodes[0].0, nodes[0].1, nodes[nodes.len() - 1]), (0.0, 0.0, (4.0, 4.0, QCurve)))
    });
    cases.add("cu2qu test_ignore_components", |dir| {
        let shapes = vec![Shape::Component(Component::new("b", 0.0, 0.0)), round(100.0)];
        let (result, fonts) = converted(&[master(dir, "One", shapes, vec![flat()])], dir, json!({}))?;
        ensure(changed(&result, 0).contains(&"a"), || result.to_string())?;
        equal(layer(&fonts[0], "a").shapes.iter().filter(|s| matches!(s, Shape::Component(_))).count(), 1)?;
        equal(kinds(&fonts[0], "a")[0].contains(&Curve), false)
    });
    cases.add("cu2qu test_overlapping_start_end_points", |dir| {
        let lines = |x: [f64; 4]| contour(true, &[(x[0], 651.0, Line), (x[1], 101.0, Line), (x[2], 101.0, Line), (x[3], 651.0, Line)]);
        let inputs = [master(dir, "One", vec![lines([0.0; 4])], Vec::new()), master(dir, "Two", vec![lines([1.0, 2.0, 3.0, 4.0])], Vec::new())];
        let (_, fonts) = converted(&inputs, dir, json!({"interpolatable": true}))?;
        equal(nodes(&fonts[0], "a"), vec![vec![(0.0, 651.0, Line), (0.0, 651.0, Line), (0.0, 101.0, Line), (0.0, 101.0, Line)]])?;
        equal(nodes(&fonts[1], "a"), vec![vec![(1.0, 651.0, Line), (4.0, 651.0, Line), (3.0, 101.0, Line), (2.0, 101.0, Line)]])
    });
    cases.add("cu2qu test_ignore_empty_glyphs", |dir| {
        let inputs = [master(dir, "One", vec![flat()], Vec::new()), master(dir, "Two", Vec::new(), Vec::new())];
        let (_, fonts) = converted(&inputs, dir, json!({"interpolatable": true, "keepDirection": true}))?;
        equal(nodes(&fonts[0], "a"), vec![vec![(0.0, 0.0, Line), (0.0, 3.0, OffCurve), (3.0, 3.0, QCurve)]])?;
        equal(nodes(&fonts[1], "a"), Vec::new())
    });
    // The outer masters need one and several quadratic curves, so they match only when converted
    // together, whatever the masters without contours do.
    cases.add("ours: masters beside empty and composite ones are converted together", |dir| {
        let composite = vec![Shape::Component(Component::new("b", 0.0, 0.0))];
        let inputs = [
            master(dir, "One", vec![round(4.0)], vec![flat()]),
            master(dir, "Two", Vec::new(), vec![flat()]),
            master(dir, "Three", composite, vec![flat()]),
            master(dir, "Four", vec![round(1000.0)], vec![flat()]),
        ];
        let (_, fonts) = converted(&inputs, dir, json!({"interpolatable": true}))?;
        equal(kinds(&fonts[0], "a"), kinds(&fonts[3], "a"))?;
        ensure(nodes(&fonts[3], "a")[0].len() > 4, || format!("{:?}", nodes(&fonts[3], "a")))
    });
    cases.add("ours: the masters of one source have to match with interpolatable only", |dir| {
        let mut font = Font::new("Pair");
        let mut bold = font.masters[0].clone();
        (bold.id, bold.name) = ("bold".into(), "Bold".into());
        Arc::make_mut(&mut font.masters).push(bold);
        {
            let mut glyph = font.glyph_mut("a").unwrap();
            glyph.layers[0].shapes = vec![round(100.0)];
            let mut layer = Layer::new("bold", 600.0);
            layer.shapes = vec![round(900.0), flat()];
            glyph.layers.push(layer);
        }
        let source = dir.join("Pair.glyphcraft");
        save(&font, &source, SaveFormat::Native).unwrap();
        let (result, fonts) = converted(std::slice::from_ref(&source), dir, json!({}))?;
        ensure(changed(&result, 0).contains(&"a"), || result.to_string())?;
        ensure(fonts[0].glyph("a").unwrap().layers.iter().all(|l| !format!("{:?}", l.shapes).contains("kind: Curve")), || "a curve is left".into())?;
        let refused = run(&[source], dir, json!({"interpolatable": true, "output": dir.join("no.glyphcraft")}));
        ensure(refused.is_err() && !dir.join("no.glyphcraft").exists(), || format!("{refused:?}"))
    });
    cases.add("ours: a conversion back to cubic takes the record away", |dir| {
        let input = master(dir, "One", vec![round(100.0)], vec![flat()]);
        let (result, fonts) = converted(&[input], dir, json!({"keepDirection": true}))?;
        equal(record(&fonts[0]), Some("quadratic"))?;
        let cubic = dir.join("Cubic.ufo");
        Session::new()
            .execute("outlines.convertCurves", &json!({"input": outputs(&result)[0], "to": "cubic", "output": cubic}))
            .map_err(|e| e.to_string())?;
        equal(record(&font(&cubic)?), None)?;
        let (_, again) = converted(&[cubic], dir, json!({"keepDirection": true}))?;
        equal(kinds(&again[0], "a")[0].contains(&Curve), false)
    });
}

// ── The suite's UFOs and font ──────────────────────────────────────────────────────────────────

fn corpus() -> Option<PathBuf> {
    let root = std::env::var_os("GLYPHCRAFT_CORPUS").map_or_else(|| FsPath::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus"), PathBuf::from);
    Some(root.join("fonttools/Tests")).filter(|tests| tests.is_dir())
}

fn roboto(cases: &mut Cases, tests: &FsPath) {
    let ufos = ["Regular", "Bold"].map(|style| tests.join(format!("cu2qu/data/RobotoSubset-{style}.ufo")));

    // The em has 2048 units: 0.001 em is cu2qu's default, 0.002 em the 4.096 units of the suite.
    type Lengths = &'static [(usize, usize)];
    let lists: [(&str, f64, Value, Lengths); 4] = [
        ("cu2qu FontsToQuadraticTest test_stats", 0.001, json!([]), &[(1, 1), (2, 79), (3, 130), (4, 2)]),
        ("cu2qu FontsToQuadraticTest test_max_err", 0.002, json!([]), &[(1, 5), (2, 193), (3, 14)]),
        ("cu2qu GlyphsToQuadraticTest test_stats", 1.0 / 2048.0, json!(["a"]), &[(2, 1), (3, 7), (4, 3), (5, 1)]),
        ("cu2qu GlyphsToQuadraticTest test_max_err", 0.002, json!(["a"]), &[(2, 11), (3, 1)]),
    ];
    for (name, error, glyphs, want) in lists {
        let ufos = ufos.clone();
        cases.add(name, move |dir| {
            let more = json!({"interpolatable": true, "keepDirection": true, "maxError": error, "glyphs": glyphs});
            let (result, fonts) = converted(&ufos, dir, more)?;
            let want: BTreeMap<usize, usize> = want.iter().copied().collect();
            for font in &fonts {
                equal(spline_lengths(font), want.clone())?;
            }
            equal(result["results"][0]["segments"].as_u64(), Some(want.values().sum::<usize>() as u64))?;
            fonts[0].glyphs.iter().try_for_each(|g| equal(kinds(&fonts[0], &g.name), kinds(&fonts[1], &g.name)))
        });
    }

    let inputs = ufos.clone();
    cases.add("cu2qu test_modified, lines-only and has-curves", move |dir| {
        let (result, _) = converted(&inputs, dir, json!({"interpolatable": true, "keepDirection": true}))?;
        for i in 0..2 {
            let names = changed(&result, i);
            equal(["A", "B", "a"].map(|g| names.contains(&g)), [false, true, true])?;
        }
        Ok(())
    });

    let inputs = ufos.clone();
    cases.add("cu2qu test_reverse_direction", move |dir| {
        let (result, fonts) = converted(&inputs, dir, json!({"interpolatable": true}))?;
        for (i, input) in inputs.iter().enumerate() {
            ensure(changed(&result, i).contains(&"A"), || format!("A is not among {:?}", changed(&result, i)))?;
            let mut want: Vec<Path> = contours(&font(input)?, "A").into_iter().cloned().collect();
            want.iter_mut().for_each(Path::reverse);
            let want: Vec<Nodes> = want.iter().map(|p| p.nodes.iter().map(|n| (n.x, n.y, n.kind)).collect()).collect();
            equal(nodes(&fonts[i], "A"), want)?;
        }
        Ok(())
    });

    let inputs = ufos.clone();
    cases.add("cu2qu test_different_glyphsets", move |dir| {
        let fewer = dir.join("Fewer.ufo");
        let mut font = font(&inputs[0])?;
        ensure(font.glyphs.remove("a").is_some(), || "no glyph a".into())?;
        save(&font, &fewer, SaveFormat::Ufo).map_err(|e| e.to_string())?;
        let (result, fonts) = converted(&[fewer, inputs[1].clone()], dir, json!({"interpolatable": true}))?;
        ensure(fonts[0].glyph("a").is_none(), || "a came back".into())?;
        ensure(changed(&result, 1).contains(&"a") && !kinds(&fonts[1], "a").concat().contains(&Curve), || "a is not converted".into())
    });

    for (i, mixed) in [(0, false), (1, true)] {
        let input = ufos[i].clone();
        cases.add(format!("cu2qu test_single_font, {}", if mixed { "mixed" } else { "quadratic" }), move |dir| {
            let (result, fonts) = converted(&[input], dir, json!({"maxError": 0.002, "mixed": mixed}))?;
            ensure(changed(&result, 0).contains(&"a"), || result.to_string())?;
            let left: Vec<NodeKind> = fonts[0].glyphs.iter().flat_map(|g| kinds(&fonts[0], &g.name).concat()).collect();
            equal((left.contains(&QCurve), left.contains(&Curve)), (true, mixed))
        });
    }

    // A second run finds the record of the first and copies the files, contours included.
    for (name, mixed, kind) in
        [("cu2qu test_remember_curve_type_quadratic", false, "quadratic"), ("cu2qu test_remember_curve_type_mixed", true, "mixed")]
    {
        let inputs = ufos.clone();
        cases.add(name, move |dir| {
            let (result, first) = converted(&inputs, dir, json!({"interpolatable": true, "mixed": mixed}))?;
            equal(first.iter().map(record).collect::<Vec<_>>(), vec![Some(kind); 2])?;
            equal(kinds(&first[0], "a"), kinds(&first[1], "a"))?;
            let again = dir.join("again");
            std::fs::create_dir_all(&again).unwrap();
            let (result, second) = converted(&outputs(&result), &again, json!({"interpolatable": true}))?;
            for (i, (a, b)) in first.iter().zip(&second).enumerate() {
                equal(result["results"][i]["alreadyConverted"].as_bool(), Some(true))?;
                equal(changed(&result, i), Vec::new())?;
                a.glyphs.iter().try_for_each(|g| equal(nodes(b, &g.name), nodes(a, &g.name)))?;
            }
            Ok(())
        });
    }
    let input = ufos[0].clone();
    cases.add("cu2qu test_no_remember_curve_type, some glyphs only", move |dir| {
        let (_, fonts) = converted(&[input], dir, json!({"glyphs": ["a"]}))?;
        equal(record(&fonts[0]), None)
    });
    let inputs = ufos.clone();
    cases.add("cu2qu test_interpolatable_inplace", move |dir| {
        let copies: Vec<PathBuf> = inputs.iter().map(|p| dir.join(p.file_name().unwrap())).collect();
        for (from, to) in inputs.iter().zip(&copies) {
            save(&font(from)?, to, SaveFormat::Ufo).map_err(|e| e.to_string())?;
        }
        let more = json!({"interpolatable": true, "inPlace": true});
        let (_, first) = converted(&copies, dir, more.clone())?;
        let (_, second) = converted(&copies, dir, more)?;
        for (a, b) in first.iter().zip(&second) {
            equal(record(b), Some("quadratic"))?;
            a.glyphs.iter().try_for_each(|g| equal(nodes(b, &g.name), nodes(a, &g.name)))?;
        }
        Ok(())
    });
    for (name, error) in [("cu2qu test_reject_zero_tolerance", 0.0), ("ours: a negative tolerance is refused", -0.001)] {
        let inputs = ufos.clone();
        cases.add(name, move |dir| {
            let refused = run(&inputs, dir, json!({"interpolatable": true, "maxError": error}));
            ensure(refused.is_err(), || format!("{refused:?}"))?;
            equal(std::fs::read_dir(dir.join("out")).unwrap().count(), 0)
        });
    }
}

fn compiled(cases: &mut Cases, tests: &FsPath) {
    let input = tests.join("qu2cu/data/NotoSansArabic-Regular.quadratic.subset.ttf");
    for (name, all_cubic) in [("qu2cu test_no_output", false), ("qu2cu test_all_cubic", true)] {
        let input = input.clone();
        cases.add(name, move |dir| {
            let copy = dir.join("Arabic.ttf");
            std::fs::write(&copy, std::fs::read(&input).map_err(|e| e.to_string())?).unwrap();
            let result = Session::new()
                .execute("outlines.convertCurves", &json!({"input": copy, "to": "cubic", "allCubic": all_cubic}))
                .map_err(|e| e.to_string())?;
            let output = dir.join("Arabic.cubic.ttf");
            equal(outputs(&result), vec![output.clone()])?;
            let read = |path: &FsPath| glyphcraft_tables::read(&std::fs::read(path).unwrap(), 0).map_err(|e| e.to_string());
            let (before, after) = (read(&copy)?, read(&output)?);
            equal(after.get(*b"head").map(|head| head[52..54].to_vec()), Some(vec![0, 1]))?;
            // Every curve cubic can take more points than the splines had.
            let size = |font: &glyphcraft_tables::SfntFont| font.get(*b"glyf").map_or(0, |t| t.len());
            ensure(all_cubic || size(&after) < size(&before), || format!("glyf grew from {} to {} bytes", size(&before), size(&after)))
        });
    }
    cases.add("qu2cu test_rejects_non_positive_conversion_error", move |dir| {
        let refused = run(&[input], dir, json!({"to": "cubic", "maxError": 0}));
        ensure(refused.is_err(), || format!("{refused:?}"))?;
        equal(std::fs::read_dir(dir.join("out")).unwrap().count(), 0)
    });
}
