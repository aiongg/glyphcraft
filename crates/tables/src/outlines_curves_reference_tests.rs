//! Contours drawn, converted and written back as `glyf` points, against the cases of fontTools' pen
//! tests. Every case has a name, and one report lists all that fail.
//!
//! The cases are ported from fontTools (<https://github.com/fonttools/fonttools>, at the commit
//! pinned in xtask/corpus.toml):
//!
//! - `Cu2QuPen`, `Qu2CuPen`: `Tests/pens/{cu2quPen,qu2cuPen}_test.py`, Apache License 2.0, Copyright
//!   2016 Google Inc. The glyphs of their `data` folder are read from `corpus/`.
//! - `TTGlyphPen`: `Tests/pens/ttGlyphPen_test.py`, MIT License, Copyright (c) 2017 Just van Rossum.
//!   Its fonts are the `.ttx` files of `Tests/ttLib/data` in `corpus/`.
//!
//! Without the corpus the cases that read it are skipped, which the test says. Left out, because
//! `glyf` contours cannot hold them: curves with one or more than two off-curve points between
//! on-curve ones that are not implied, open contours, and pens called out of order. The composites
//! of `ttGlyphPen_test.py` belong to the compiler, whose own tests cover them.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

use super::*;
use crate::sfnt::Flavour;
use crate::ttx::{ImportOptions, import};

/// Cases where we differ from the suite on purpose, with the reason. A case listed here that
/// passes is reported too.
const ACCEPTED: &[(&str, &str)] =
    &[("TTGlyphPen test_closePath_ignoresAnchors", "a contour of one point stays: instructions and composites of a font can name it by its number")];

type Outcome = std::result::Result<(), String>;

#[derive(Default)]
struct Cases(Vec<(String, Box<dyn FnOnce() -> Outcome>)>);

impl Cases {
    fn add(&mut self, name: impl Into<String>, case: impl FnOnce() -> Outcome + 'static) {
        self.0.push((name.into(), Box::new(case)));
    }
}

#[test]
fn every_case_of_the_reference_pens_holds() {
    let mut cases = Cases::default();
    converted_segments(&mut cases);
    written_points(&mut cases);
    match corpus() {
        Some(tests) => corpus_cases(&mut cases, &tests),
        None => eprintln!("corpus/fonttools absent: its glyphs and fonts are skipped (cargo xtask corpus --fetch)"),
    }

    let total = cases.0.len();
    let mut names = std::collections::HashSet::new();
    let mut failures = Vec::new();
    for (name, case) in cases.0 {
        let outcome = catch_unwind(AssertUnwindSafe(case)).unwrap_or_else(|_| Err("panicked; the message is above".into()));
        let accepted = ACCEPTED.iter().any(|(n, _)| *n == name);
        match outcome {
            Err(why) if !accepted => failures.push(format!("{name}: {why}")),
            Ok(()) if accepted => failures.push(format!("{name}: passes now; take it off the accepted differences")),
            _ => {}
        }
        assert!(names.insert(name.clone()), "two cases are called {name}");
    }
    assert!(failures.is_empty(), "{} of {total} cases fail:\n{}", failures.len(), failures.join("\n"));
}

fn equal<T: PartialEq + std::fmt::Debug>(got: T, want: T) -> Outcome {
    if got == want { Ok(()) } else { Err(format!("expected {want:?}, got {got:?}")) }
}

/// Are the segments the same, each coordinate within a millionth of a unit?
fn near(got: &[Op], want: &[Op]) -> Outcome {
    let same = |a: &P, b: &P| (a.0 - b.0).abs() <= 1e-6 && (a.1 - b.1).abs() <= 1e-6;
    let all = |a: &[P], b: &[P]| a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b));
    let matches = got.len() == want.len()
        && got.iter().zip(want).all(|(g, w)| match (g, w) {
            (Op::Move(a), Op::Move(b)) | (Op::Line(a), Op::Line(b)) => same(a, b),
            (Op::Quad(a, Some(p)), Op::Quad(b, Some(q))) | (Op::Cubic(a, p), Op::Cubic(b, q)) => all(a, b) && same(p, q),
            (Op::Quad(a, None), Op::Quad(b, None)) => all(a, b),
            (Op::Close, Op::Close) => true,
            _ => false,
        });
    if matches { Ok(()) } else { Err(format!("expected {want:?}, got {got:?}")) }
}

fn quad(points: &[P]) -> Op {
    let (end, offs) = points.split_last().unwrap();
    Op::Quad(offs.to_vec(), Some(*end))
}

fn cube(a: P, b: P, end: P) -> Op {
    Op::Cubic(vec![a, b], end)
}

fn converted_segments(cases: &mut Cases) {
    let origin = Op::Move((0.0, 0.0));

    // Cubic to quadratic: name, tolerance, keep what one quadratic cannot replace, curve, result.
    let arch = cube((0.0, 1.0), (2.0, 1.0), (2.0, 0.0));
    let raised = cube((2.0, 2.0), (4.0, 2.0), (6.0, 0.0));
    for (name, tolerance, mixed, from, to) in [
        ("Cu2QuPen test_curveTo_3_points", 1.0, false, cube((1.0, 1.0), (2.0, 2.0), (3.0, 3.0)), quad(&[(0.75, 0.75), (2.25, 2.25), (3.0, 3.0)])),
        ("Cu2QuPen test_qCurveTo_more_than_1_point", 1.0, false, quad(&[(1.0, 1.0), (2.0, 2.0)]), quad(&[(1.0, 1.0), (2.0, 2.0)])),
        ("Cu2QuPen test_segment_pen_cubic", 0.1, true, arch.clone(), arch),
        ("Cu2QuPen test_segment_pen_quadratic", 0.1, true, raised, quad(&[(3.0, 3.0), (6.0, 0.0)])),
    ] {
        let start = origin.clone();
        cases.add(name, move || {
            let converted = usize::from(from != to);
            let (ops, count) = cu2qu_contour(vec![start.clone(), from, Op::Close], tolerance, mixed)?;
            near(&ops, &[start, to, Op::Close])?;
            equal(count, converted)
        });
    }

    // Quadratic to cubic at 1 unit: contours that stay as they are.
    let off_curve_only = vec![Op::Quad(vec![(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)], None), Op::Close];
    for (name, contour) in [
        ("Qu2CuPen test_qCurveTo_2_points", vec![origin.clone(), quad(&[(1.0, 1.0), (2.0, 2.0)]), Op::Close]),
        ("Qu2CuPen test_qCurveTo_3_points_no_conversion", vec![origin.clone(), quad(&[(0.0, 3.0), (1.0, 3.0), (1.0, 0.0)]), Op::Close]),
        ("Qu2CuPen test_qCurveTo_no_oncurve_points", off_curve_only.clone()),
        ("Qu2CuPen test_curveTo_3_points", vec![origin.clone(), cube((1.0, 1.0), (2.0, 2.0), (3.0, 3.0)), Op::Close]),
    ] {
        cases.add(name, move || equal(qu2cu_contour(contour.clone(), 1.0, false)?, (contour, 0)));
    }
    cases.add("Qu2CuPen no on-curve points, all cubic, is refused", move || equal(qu2cu_contour(off_curve_only, 1.0, true).is_err(), true));
    cases.add("Qu2CuPen test_all_cubic", || {
        let contour = vec![
            Op::Move((1204.0, 347.0)),
            quad(&[(1255.0, 347.0), (1323.0, 433.0), (1323.0, 467.0)]),
            quad(&[(1323.0, 478.0), (1310.0, 492.0), (1302.0, 492.0)]),
            quad(&[(1295.0, 492.0), (1289.0, 484.0)]),
            Op::Line((1272.0, 461.0)),
            quad(&[(1256.0, 439.0), (1221.0, 416.0), (1200.0, 416.0)]),
            quad(&[(1181.0, 416.0), (1141.0, 440.0), (1141.0, 462.0)]),
            quad(&[(1141.0, 484.0), (1190.0, 565.0), (1190.0, 594.0)]),
            quad(&[(1190.0, 607.0), (1181.0, 634.0), (1168.0, 634.0)]),
            quad(&[(1149.0, 634.0), (1146.0, 583.0), (1081.0, 496.0), (1081.0, 463.0)]),
            quad(&[(1081.0, 417.0), (1164.0, 347.0), (1204.0, 347.0)]),
            Op::Close,
        ];
        let (ops, made) = qu2cu_contour(contour, 1.0, true)?;
        equal(ops.iter().filter(|op| matches!(op, Op::Quad(..))).count(), 0)?;
        equal(ops.iter().filter(|op| matches!(op, Op::Cubic(..))).count(), made)
    });
}

/// The points the pen makes of the segments.
fn written(ops: &[Op]) -> Points {
    let mut pen = Pen::default();
    pen.replay(ops);
    pen.out
}

/// The points after they were written as a glyph and read again.
fn stored(points: &Points) -> std::result::Result<Points, String> {
    Points::read(&encode_points(points)?)
}

/// The segments of every contour.
fn drawn(g: &Points) -> std::result::Result<Vec<Op>, String> {
    let mut ops = Vec::new();
    for (start, last) in g.contours() {
        ops.extend(draw_contour(&g.points[start..=last], &g.flags[start..=last])?);
    }
    Ok(ops)
}

fn written_points(cases: &mut Cases) {
    let contour = |rest: &[Op]| {
        let mut ops = vec![Op::Move((0.0, 0.0)), Op::Line((100.0, 0.0))];
        ops.extend_from_slice(rest);
        ops.push(Op::Close);
        ops
    };
    let back = quad(&[(100.0, 50.0), (50.0, 100.0), (0.0, 0.0)]);
    let beside = quad(&[(100.0, 50.0), (50.0, 100.0), (30.0, 30.0)]);
    for (name, ops, count) in [
        ("TTGlyphPen test_remove_extra_move_points", contour(std::slice::from_ref(&back)), 4),
        ("TTGlyphPen test_keep_move_point", contour(&[beside]), 5),
        ("TTGlyphPen test_keep_duplicate_end_point", contour(&[back, Op::Line((0.0, 0.0))]), 5),
        ("TTGlyphPen test_closePath_ignoresAnchors", vec![Op::Move((0.0, 0.0)), Op::Close], 0),
        ("TTGlyphPen test_skip_empty_contours", vec![Op::Close, Op::Close], 0),
    ] {
        cases.add(name, move || {
            let g = written(&ops);
            equal((g.points.len(), g.ends.last().map_or(0, |e| e + 1)), (count, count))?;
            equal(g.points.first().copied(), (count > 0).then_some((0.0, 0.0)))
        });
    }

    cases.add("TTGlyphPen test_cubic_simple", || {
        let ops = vec![Op::Move((0.0, 0.0)), cube((0.0, 1.0), (1.0, 1.0), (1.0, 0.0)), Op::Close];
        let g = written(&ops);
        equal(g.points.clone(), vec![(0.0, 0.0), (0.0, 1.0), (1.0, 1.0), (1.0, 0.0)])?;
        equal(g.flags.clone(), vec![ON, CUBIC, CUBIC, ON])?;
        equal(drawn(&g)?, ops.clone())?;
        equal(drawn(&stored(&g)?)?, ops)
    });

    // A contour that starts between two off-curve points of one curve run, alone and after another
    // contour, whose points it must not take in.
    for (name, before) in [
        ("TTGlyphPen test_cubic_wrap_stays_in_current_contour, alone", None),
        ("TTGlyphPen test_cubic_wrap_stays_in_current_contour, after lines", Some(ON)),
        ("TTGlyphPen test_cubic_wrap_stays_in_current_contour, after a quadratic", Some(0)),
    ] {
        cases.add(name, move || {
            let mut g = Points::default();
            if let Some(flag) = before {
                g = Points { points: vec![(0.0, 0.0), (100.0, 0.0), (0.0, 100.0)], flags: vec![flag; 3], ends: vec![2] };
            }
            g.points.extend([(0.0, 200.0), (100.0, 300.0), (200.0, 200.0), (300.0, 100.0), (0.0, 100.0)]);
            g.flags.extend([CUBIC, CUBIC, ON, CUBIC, CUBIC]);
            g.ends.push(g.points.len() - 1);
            let read = stored(&g)?;
            equal(&read, &g)?;
            let ops = drawn(&read)?;
            let want = [
                Op::Move((200.0, 200.0)),
                cube((300.0, 100.0), (0.0, 100.0), (0.0, 150.0)),
                cube((0.0, 200.0), (100.0, 300.0), (200.0, 200.0)),
                Op::Close,
            ];
            equal(&ops[ops.len() - 4..], &want[..])
        });
    }

    let halves = |after: P| vec![Op::Move((0.0, 0.0)), cube((0.0, 1.0), (1.0, 2.0), (2.0, 2.0)), cube(after, (4.0, 1.0), (4.0, 0.0)), Op::Close];
    let smooth = halves((3.0, 2.0));
    let whole = [(0.0, 0.0), (0.0, 1.0), (1.0, 2.0), (2.0, 2.0), (3.0, 2.0), (4.0, 1.0), (4.0, 0.0)];
    let merged = [whole[0], whole[1], whole[2], whole[4], whole[5], whole[6]];
    let corner = [whole[0], whole[1], whole[2], whole[3], (3.0, 3.0), whole[5], whole[6]];
    let all_flags = vec![ON, CUBIC, CUBIC, ON, CUBIC, CUBIC, ON];
    let merged_flags = vec![ON, CUBIC, CUBIC, CUBIC, CUBIC, ON];
    let twice = [smooth.clone(), smooth.clone()].concat();
    for (name, drop, ops, points, flags, ends) in [
        ("TTGlyphPen test_cubic_topology, two curves with a corner", true, halves((3.0, 3.0)), corner.to_vec(), all_flags.clone(), vec![6]),
        ("TTGlyphPen test_cubic_topology, two smooth curves", true, smooth.clone(), merged.to_vec(), merged_flags.clone(), vec![5]),
        ("TTGlyphPen test_cubic_topology, implied points kept", false, smooth, whole.to_vec(), all_flags, vec![6]),
        ("TTGlyphPen test_cubic_topology, two contours", true, twice, [merged, merged].concat(), merged_flags.repeat(2), vec![5, 11]),
    ] {
        cases.add(name, move || {
            let mut g = written(&ops);
            if drop {
                drop_implied(&mut g);
            }
            equal(&g, &Points { points, flags, ends })?;
            equal(drawn(&stored(&g)?)?, ops)
        });
    }
}

// ── The files of the suite ─────────────────────────────────────────────────────────────────────

fn corpus() -> Option<PathBuf> {
    let root = std::env::var_os("GLYPHCRAFT_CORPUS").map_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus"), PathBuf::from);
    Some(root.join("fonttools/Tests")).filter(|tests| tests.is_dir())
}

/// The segments of the contours of a GLIF file, whose off-curve points are cubic when `cubic`.
fn glif(file: &Path, cubic: bool) -> std::result::Result<Vec<Vec<Op>>, String> {
    let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let value = |tag: &str, name: &str| Some(tag.split_once(&format!(" {name}=\""))?.1.split_once('"')?.0.to_string());
    let number = |tag: &str, name: &str| value(tag, name).and_then(|v| v.parse::<f64>().ok()).ok_or_else(|| format!("no {name} in {tag}"));
    let mut out = Vec::new();
    for contour in text.split("<contour>").skip(1) {
        let contour = contour.split("</contour>").next().unwrap_or_default();
        let (mut points, mut flags) = (Vec::new(), Vec::new());
        for tag in contour.split("<point").skip(1) {
            points.push((number(tag, "x")?, number(tag, "y")?));
            flags.push(match value(tag, "type") {
                Some(_) => ON,
                None if cubic => CUBIC,
                None => 0,
            });
        }
        out.push(draw_contour(&points, &flags)?);
    }
    if out.is_empty() { Err(format!("no contours in {}", file.display())) } else { Ok(out) }
}

fn corpus_cases(cases: &mut Cases, tests: &Path) {
    let glyphs = tests.join("pens/data");
    for (name, file) in [
        ("Cu2QuPen test_convert_simple_glyph, a", "a.glif"),
        ("Cu2QuPen test_convert_simple_glyph, A", "A_.glif"),
        ("Cu2QuPen test_convert_mixed_glyph", "E_acute.glif"),
    ] {
        let glyphs = glyphs.clone();
        cases.add(name, move || {
            let (cubic, want) = (glif(&glyphs.join("cubic").join(file), true)?, glif(&glyphs.join("quadratic").join(file), false)?);
            equal(cubic.len(), want.len())?;
            cubic.into_iter().zip(want).try_for_each(|(c, w)| near(&cu2qu_contour(c, 1.0, false)?.0, &w))
        });
    }
    for (name, file) in [("Qu2CuPen test_convert_simple_glyph, a", "a.glif"), ("Qu2CuPen test_convert_simple_glyph, A", "A_.glif")] {
        let glyphs = glyphs.clone();
        cases.add(name, move || {
            let (quadratic, want) = (glif(&glyphs.join("quadratic").join(file), false)?, glif(&glyphs.join("cubic").join(file), true)?);
            equal(quadratic.len(), want.len())?;
            quadratic.into_iter().zip(want).try_for_each(|(q, w)| near(&qu2cu_contour(q, 1.0, true)?.0, &w))
        });
    }
    for (name, file) in [
        ("TTGlyphPen test_e2e_linesAndSimpleComponents", "TestTTF-Regular.ttx"),
        ("TTGlyphPen test_e2e_curvesAndComponentTransforms", "TestTTFComplex-Regular.ttx"),
    ] {
        let data = tests.join("ttLib/data");
        cases.add(name, move || {
            let read = |file: &str| std::fs::read_to_string(data.join(file)).map_err(|e| format!("{file}: {e}"));
            // The second file has no `head`, `hhea` and `loca`, which reading outlines takes: both
            // get those of the first. Reading `glyf` fills in what depends on the glyphs.
            let headers = ImportOptions { tables: vec![*b"head", *b"hhea", *b"loca"], ..ImportOptions::default() };
            let base = import(SfntFont::new(Flavour::TrueType), &read("TestTTF-Regular.ttx")?, &headers).map_err(|e| e.to_string())?;
            let text = read(file)?;
            let font = import(base, &text, &ImportOptions::default()).map_err(|e| e.to_string())?;
            let work = Work::read(&font).map_err(|e| e.to_string())?;
            let mut simple = 0;
            for (gid, glyph) in work.glyphs.iter().enumerate().filter(|(_, g)| matches!(g.parsed, Parsed::Simple { .. })) {
                let before = Points::read(&glyph.bytes)?;
                let after = written(&drawn(&before)?);
                equal(&after, &before).map_err(|why| format!("glyph {gid}: {why}"))?;
                simple += 1;
            }
            if simple > 0 { Ok(()) } else { Err("the font has no simple glyph".into()) }
        });
    }
}
