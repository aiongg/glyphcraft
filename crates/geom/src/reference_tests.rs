//! Curve conversion and segments against the cases of fontTools' test suite. Every case has a name,
//! and one report lists all that fail.
//!
//! The cases are ported from fontTools (<https://github.com/fonttools/fonttools>, at the commit
//! pinned in xtask/corpus.toml):
//!
//! - `cu2qu`: `Tests/cu2qu/cu2qu_test.py`, Apache License 2.0, Copyright 2016 Google Inc. Its
//!   `data/curves.json` is read from `corpus/`; without it the cases that need it pass and say so.
//! - `qu2cu`: `Tests/qu2cu/qu2cu_test.py`, Apache License 2.0, Copyright 2023 Behdad Esfahbod.
//! - `bezierTools`: `Tests/misc/bezierTools_test.py`, MIT License, Copyright (c) 2017 Just van Rossum.
//!
//! The cases named `ours` are our own. Left out, because this crate has no such function: a
//! tolerance for each source (the sources of one design have one em), the roots of a cubic
//! polynomial, arc lengths, and what `splitLine` and `splitQuadratic` do at an end point or where
//! the line only touches the curve (pieces without length; nothing is cut here).

use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

use kurbo::{CubicBez, Line, ParamCurve as _, Point, QuadBez};

use crate::Piece;
use crate::crossings::{line_piece_crossings, piece_crossings};
use crate::cu2qu_multi::{MAX_CURVE_COORDINATE, MAX_QUADRATIC_PIECES, cubics_to_quadratic_splines, curves_to_quadratic};
use crate::qu2cu::{Curve, Qu2CuError, quadratic_to_curves};

type P = (f64, f64);
type Outcome = Result<(), String>;
/// Name, curves per group, groups, tolerance, and how many groups have each number of pieces.
type Counts = (&'static str, usize, usize, f64, &'static [(usize, usize)]);
/// Name, splines, tolerance, whether every curve is made cubic, and the curves expected.
type ToCubic = (&'static str, Vec<Vec<P>>, f64, bool, Vec<Vec<P>>);
/// Name, curve, where a line cuts it, whether the line is horizontal, and the pieces expected.
type CutByLine = (&'static str, &'static [P], f64, bool, &'static [&'static [P]]);
/// Name, curve, the parameters where it is cut, and the pieces expected.
type CutAt = (&'static str, &'static [P], &'static [f64], &'static [&'static [P]]);

#[derive(Default)]
struct Cases(Vec<(String, Box<dyn FnOnce() -> Outcome>)>);

impl Cases {
    fn add(&mut self, name: impl Into<String>, case: impl FnOnce() -> Outcome + 'static) {
        self.0.push((name.into(), Box::new(case)));
    }
}

#[test]
fn every_case_of_the_reference_suite_holds() {
    let mut cases = Cases::default();
    cu2qu_on_the_curves_of_the_suite(&mut cases);
    cu2qu(&mut cases);
    qu2cu(&mut cases);
    bounds_and_points(&mut cases);
    splits(&mut cases);
    crossings(&mut cases);

    let total = cases.0.len();
    let mut names = std::collections::HashSet::new();
    let mut failures = Vec::new();
    for (name, case) in cases.0 {
        let outcome = catch_unwind(AssertUnwindSafe(case)).unwrap_or_else(|_| Err("panicked; the message is above".into()));
        if let Err(why) = outcome {
            failures.push(format!("{name}: {why}"));
        }
        assert!(names.insert(name.clone()), "two cases are called {name}");
    }
    assert!(failures.is_empty(), "{} of {total} cases fail:\n{}", failures.len(), failures.join("\n"));
}

fn ensure(holds: bool, why: impl FnOnce() -> String) -> Outcome {
    if holds { Ok(()) } else { Err(why()) }
}

fn equal<T: PartialEq + std::fmt::Debug>(got: T, want: T) -> Outcome {
    ensure(got == want, || format!("expected {want:?}, got {got:?}"))
}

/// Are the lists of points the same, each coordinate within `margin` units?
fn near(got: &[P], want: &[P], margin: f64) -> Outcome {
    let same = got.len() == want.len() && got.iter().zip(want).all(|(g, w)| (g.0 - w.0).abs() <= margin && (g.1 - w.1).abs() <= margin);
    ensure(same, || format!("expected {want:?}, got {got:?}"))
}

fn xy(p: Point) -> P {
    (p.x, p.y)
}

// ── cu2qu ──────────────────────────────────────────────────────────────────────────────────────

fn cubic(p: [P; 4]) -> CubicBez {
    let [a, b, c, d] = p;
    CubicBez::new(a, b, c, d)
}

/// The points of the splines for `curves`.
fn splines(curves: &[CubicBez], tolerance: f64) -> Result<Vec<Vec<P>>, String> {
    let found = cubics_to_quadratic_splines(curves, tolerance).ok_or("no splines")?;
    Ok(found.iter().map(|s| s.points().iter().map(|p| xy(*p)).collect()).collect())
}

/// The points of the spline for one curve.
fn spline(curve: [P; 4], tolerance: f64) -> Result<Vec<P>, String> {
    splines(&[cubic(curve)], tolerance)?.pop().ok_or_else(|| "no spline".into())
}

fn curves_file() -> Option<PathBuf> {
    let corpus = std::env::var_os("GLYPHCRAFT_CORPUS").map_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus"), PathBuf::from);
    let file = corpus.join("fonttools/Tests/cu2qu/data/curves.json");
    if file.is_file() {
        return Some(file);
    }
    eprintln!("{} absent: skipped (cargo xtask corpus --fetch)", file.display());
    None
}

/// The 1000 curves of the suite: a JSON array of curves, each four pairs of numbers.
fn suite_curves(file: &Path) -> Result<Vec<CubicBez>, String> {
    let text = std::fs::read_to_string(file).map_err(|e| e.to_string())?;
    let numbers: Vec<f64> = text
        .split(|c: char| "[],".contains(c) || c.is_whitespace())
        .filter(|w| !w.is_empty())
        .map(|w| w.parse::<f64>().map_err(|e| format!("{w}: {e}")))
        .collect::<Result<_, _>>()?;
    let curves: Vec<CubicBez> =
        numbers.as_chunks::<8>().0.iter().map(|n| CubicBez::new((n[0], n[1]), (n[2], n[3]), (n[4], n[5]), (n[6], n[7]))).collect();
    ensure(numbers.len() == 8000, || format!("{} numbers in the file, not 8000", numbers.len()))?;
    Ok(curves)
}

/// The largest distance between the curve and its spline, at 21 parameters of every piece.
fn distance(curve: CubicBez, pieces: &[QuadBez]) -> f64 {
    let n = pieces.len() as f64;
    let mut most = 0.0f64;
    for (i, piece) in pieces.iter().enumerate() {
        for step in 0..=20 {
            let u = f64::from(step) / 20.0;
            most = most.max(curve.eval((i as f64 + u) / n).distance(piece.eval(u)));
        }
    }
    most
}

/// Converts the curves of the suite `size` at a time, up to `limit` groups, and returns how many
/// groups came out with each number of pieces. Every piece has to be within the tolerance.
fn pieces_per_group(file: &Path, size: usize, limit: usize, tolerance: f64) -> Result<BTreeMap<usize, usize>, String> {
    let curves = suite_curves(file)?;
    let mut counts = BTreeMap::new();
    let mut far = Vec::new();
    for (g, group) in curves.chunks_exact(size).take(limit).enumerate() {
        let made = curves_to_quadratic(group, tolerance).ok_or_else(|| format!("group {g} is not converted"))?;
        equal(made.len(), size)?;
        let pieces = made[0].len();
        ensure(made.iter().all(|m| m.len() == pieces), || format!("group {g} has splines of different lengths"))?;
        for (curve, made) in group.iter().zip(&made) {
            let off = distance(*curve, made);
            if off > tolerance + 1e-9 {
                far.push(format!("group {g} is {off} units off"));
            }
        }
        *counts.entry(pieces).or_insert(0) += 1;
    }
    ensure(far.is_empty(), || far.join(", "))?;
    Ok(counts)
}

fn cu2qu_on_the_curves_of_the_suite(cases: &mut Cases) {
    let Some(file) = curves_file() else { return };
    // The first two lists of counts are the suite's. The others come from fontTools itself, run on
    // the same curves in its pure Python form.
    let lists: [Counts; 5] = [
        ("cu2qu single curves at 5 units", 1, 1000, 5.0, &[(2, 6), (3, 26), (4, 82), (5, 232), (6, 360), (7, 266), (8, 28)]),
        ("cu2qu groups of three at 5 units", 3, 100, 5.0, &[(5, 11), (6, 35), (7, 49), (8, 5)]),
        ("cu2qu pairs at 5 units", 2, 500, 5.0, &[(4, 5), (5, 55), (6, 188), (7, 224), (8, 28)]),
        (
            "cu2qu single curves at 1 unit",
            1,
            1000,
            1.0,
            &[(3, 1), (4, 5), (5, 11), (6, 30), (7, 56), (8, 115), (9, 172), (10, 217), (11, 214), (12, 140), (13, 35), (14, 4)],
        ),
        ("cu2qu pairs at 1 unit", 2, 500, 1.0, &[(6, 1), (7, 2), (8, 17), (9, 56), (10, 106), (11, 153), (12, 126), (13, 35), (14, 4)]),
    ];
    for (name, size, limit, tolerance, want) in lists {
        let file = file.clone();
        cases.add(name, move || equal(pieces_per_group(&file, size, limit, tolerance)?, want.iter().copied().collect()));
    }
    cases.add("qu2cu test_roundtrip", move || {
        let mut wrong = Vec::new();
        for (i, curve) in suite_curves(&file)?.into_iter().enumerate() {
            let there = splines(&[curve], 1.0)?;
            let back = quadratic_to_curves(&there, 1.0, false).map_err(|e| e.to_string())?;
            let want = [curve.p0, curve.p1, curve.p2, curve.p3].map(xy);
            match back.as_slice() {
                [Curve::Cubic(got)] if near(got, &want, 0.001).is_ok() => {}
                _ => wrong.push(format!("curve {i}: {back:?}")),
            }
        }
        ensure(wrong.is_empty(), || wrong.join("\n"))
    });
}

fn cu2qu(cases: &mut Cases) {
    // `all_quadratic=False` keeps a curve that needs two pieces; callers decide that by the count.
    cases.add("cu2qu AllQuadraticFalse test_cubic", || {
        let made = spline([(0.0, 0.0), (0.0, 1.0), (2.0, 1.0), (2.0, 0.0)], 0.1)?;
        ensure(made.len() > 3, || format!("one quadratic does not fit: {made:?}"))
    });
    cases.add("cu2qu AllQuadraticFalse test_quadratic", || {
        let made = spline([(0.0, 0.0), (2.0, 2.0), (4.0, 2.0), (6.0, 0.0)], 0.1)?;
        near(&made, &[(0.0, 0.0), (3.0, 3.0), (6.0, 0.0)], 1e-12)
    });
    cases.add("cu2qu degenerate_all_points_equal", || equal(spline([(5.0, 5.0); 4], 0.1)?, vec![(5.0, 5.0); 3]));
    let three_equal = [(5.0, 5.0), (5.0, 5.0), (5.0, 5.0), (5.0, 5.1)];
    cases.add("cu2qu degenerate_3_points_equal_single_quad_within_tolerance", move || {
        equal(spline(three_equal, 0.1)?, vec![(5.0, 5.0), (5.0, 5.0), (5.0, 5.1)])
    });
    cases.add("cu2qu degenerate_3_points_equal_exceeding_tolerance", move || {
        near(&spline(three_equal, 0.01)?, &[(5.0, 5.0), (5.0, 5.0), (5.0, 5.025), (5.0, 5.1)], 1e-12)
    });
    cases.add("cu2qu degenerate_curve_with_collinear_points", || {
        let made = spline([(64.94, 550.998), (65.199, 550.032), (65.199, 550.032), (65.458, 549.066)], 1.0)?;
        near(&made, &[(64.94, 550.998), (65.13425, 550.2735), (65.26375, 549.7905), (65.458, 549.066)], 1e-9)
    });
    // The next two compare one coordinate to the last bit: rounded one bit lower or higher it falls
    // on the other side of a half unit.
    cases.add("cu2qu complex_division_floating_point_precision", || {
        let curves = [
            cubic([(87.0, 738.0), (90.0, 438.0), (90.0, 437.0), (90.0, 277.0)]),
            cubic([(64.0, 738.0), (63.0, 586.0), (64.0, 442.0), (64.0, 277.0)]),
        ];
        let made = splines(&curves, 1.0)?;
        equal(made.iter().map(Vec::len).collect::<Vec<_>>(), vec![7, 7])?;
        equal(made[1][5].1, 326.499_999_999_999_94)
    });
    cases.add("cu2qu split_cubic_into_three_complex_division", || {
        let curves = [
            cubic([(217.833, 408.833), (299.667, 403.833), (372.333, 463.833), (382.5, 545.167)]),
            cubic([(217.0, 413.0), (303.0, 408.0), (374.0, 468.0), (385.0, 551.0)]),
            cubic([(213.0, 426.0), (313.0, 420.0), (381.0, 482.0), (392.0, 571.0)]),
        ];
        let made = splines(&curves, 1.0)?;
        equal(made.iter().map(Vec::len).collect::<Vec<_>>(), vec![5, 5, 5])?;
        equal(made[0][3].1, 504.500_000_000_000_1)
    });
    cases.add("cu2qu curves_to_quadratic_empty_input", || equal(splines(&[], 1.0)?, Vec::new()));

    let round = [(0.0, 0.0), (0.0, 550.0), (450.0, 1000.0), (1000.0, 1000.0)];
    for (name, tolerance) in [
        ("ours: a tolerance of zero is refused", 0.0),
        ("ours: a negative tolerance is refused", -1.0),
        ("ours: a tolerance that is not a number is refused", f64::NAN),
        ("ours: an infinite tolerance is refused", f64::INFINITY),
    ] {
        cases.add(name, move || equal(spline(round, tolerance).is_err(), true));
    }
    // Without the check these end the process: kurbo's function recurses until the stack is full.
    for (name, bad) in [
        ("ours: a coordinate that is not a number is refused", f64::NAN),
        ("ours: an infinite coordinate is refused", f64::NEG_INFINITY),
        ("ours: a coordinate that overflows is refused", 1e308),
    ] {
        cases.add(name, move || {
            for i in 0..8 {
                let mut n = [0.0, 0.0, 0.0, 550.0, 450.0, 1000.0, 1000.0, 1000.0];
                n[i] = bad;
                let curve = CubicBez::new((n[0], n[1]), (n[2], n[3]), (n[4], n[5]), (n[6], n[7]));
                equal((i, cubics_to_quadratic_splines(&[cubic(round), curve], 1.0)), (i, None))?;
                equal((i, curves_to_quadratic(&[cubic(round), curve], 1.0)), (i, None))?;
            }
            Ok(())
        });
    }
    cases.add("ours: the largest coordinates give an answer", move || {
        let m = MAX_CURVE_COORDINATE;
        // Too large a curve for 100 pieces within one unit, and one that a single piece fits.
        ensure(spline([(-m, -m), (-m, m), (m, m), (m, -m)], 1.0).is_err(), || "a spline within one unit".into())?;
        equal(spline([(-m, 0.0), (-m, 0.0), (-m, 0.0), (-m, 0.0)], 1.0)?.len(), 3)
    });
    cases.add("ours: a spline has at most 100 pieces", move || {
        // 100 pieces are within the first tolerance, and 101 the fewest within the second.
        equal(spline(round, 0.000_146)?.len(), MAX_QUADRATIC_PIECES + 2)?;
        equal(spline(round, 0.000_144_2).is_err(), true)
    });
}

// ── qu2cu ──────────────────────────────────────────────────────────────────────────────────────

fn points_of(curves: &[Curve]) -> Vec<Vec<P>> {
    let points = |c: &Curve| match c {
        Curve::Quadratic(p) => p.to_vec(),
        Curve::Cubic(p) => p.to_vec(),
    };
    curves.iter().map(points).collect()
}

fn qu2cu(cases: &mut Cases) {
    let arc = [vec![(0.0, 0.0), (0.0, 1.0), (1.0, 1.0)], vec![(1.0, 1.0), (3.0, 1.0), (3.0, 0.0)]];
    let third = 1.0 / 3.0;
    let lists: [ToCubic; 5] = [
        ("qu2cu test_tuple_spline", vec![arc[0].clone()], 0.5, false, vec![arc[0].clone()]),
        (
            "qu2cu test_simple, an arch",
            vec![vec![(0.0, 0.0), (0.0, 1.0), (2.0, 1.0), (2.0, 0.0)]],
            0.1,
            true,
            vec![vec![(0.0, 0.0), (0.0, 4.0 * third), (2.0, 4.0 * third), (2.0, 0.0)]],
        ),
        (
            "qu2cu test_simple, an S",
            vec![vec![(0.0, 0.0), (0.0, 1.0), (2.0, 1.0), (2.0, 2.0)]],
            0.2,
            true,
            vec![vec![(0.0, 0.0), (0.0, 4.0 * third), (2.0, 2.0 * third), (2.0, 2.0)]],
        ),
        ("qu2cu test_simple, two curves stay quadratic", arc.to_vec(), 0.2, false, arc.to_vec()),
        (
            "qu2cu test_simple, two curves become cubic",
            arc.to_vec(),
            0.2,
            true,
            vec![
                vec![(0.0, 0.0), (0.0, 2.0 * third), (third, 1.0), (1.0, 1.0)],
                vec![(1.0, 1.0), (7.0 * third, 1.0), (3.0, 2.0 * third), (3.0, 0.0)],
            ],
        ),
    ];
    for (name, input, tolerance, all_cubic, want) in lists {
        cases.add(name, move || {
            let got = points_of(&quadratic_to_curves(&input, tolerance, all_cubic).map_err(|e| e.to_string())?);
            equal(got.len(), want.len())?;
            got.iter().zip(&want).try_for_each(|(g, w)| near(g, w, 1e-9))
        });
    }
    cases.add("qu2cu test_empty_input", || equal(quadratic_to_curves(&[], 0.5, false), Ok(Vec::new())));
    cases.add("qu2cu test_reject_disconnected_splines", || {
        let apart = [vec![(0.0, 0.0), (0.0, 1.0), (1.0, 1.0)], vec![(2.0, 2.0), (3.0, 3.0), (4.0, 4.0)]];
        equal(quadratic_to_curves(&apart, 0.5, false), Err(Qu2CuError::NotConnected))
    });
    cases.add("qu2cu test_reject_short_spline", || {
        equal(quadratic_to_curves(&[vec![(0.0, 0.0), (1.0, 1.0)]], 0.5, false), Err(Qu2CuError::BadSpline))
    });
    for (name, tolerance) in [("qu2cu a tolerance of 0", 0.0), ("qu2cu a tolerance of -1", -1.0)] {
        cases.add(name, move || {
            equal(quadratic_to_curves(&[vec![(0.0, 0.0), (0.0, 1.0), (1.0, 1.0)]], tolerance, false), Err(Qu2CuError::BadTolerance))
        });
    }
}

// ── bezierTools ────────────────────────────────────────────────────────────────────────────────

/// The line, quadratic or cubic curve through two, three or four points.
fn piece(points: &[P]) -> Piece {
    match *points {
        [a, b] => Piece::Line(Line::new(a, b)),
        [a, b, c] => Piece::Quad(QuadBez::new(a, b, c)),
        [a, b, c, d] => Piece::Cubic(CubicBez::new(a, b, c, d)),
        _ => panic!("a piece has 2 to 4 points"),
    }
}

fn points(p: &Piece) -> Vec<P> {
    match p {
        Piece::Line(l) => [l.p0, l.p1].map(xy).to_vec(),
        Piece::Quad(q) => [q.p0, q.p1, q.p2].map(xy).to_vec(),
        Piece::Cubic(c) => [c.p0, c.p1, c.p2, c.p3].map(xy).to_vec(),
    }
}

fn bounds_and_points(cases: &mut Cases) {
    let lists: [(&str, &'static [P], [f64; 4]); 5] = [
        ("bezierTools calcQuadraticBounds, an arch", &[(0.0, 0.0), (50.0, 100.0), (100.0, 0.0)], [0.0, 0.0, 100.0, 50.0]),
        ("bezierTools calcQuadraticBounds, a quarter", &[(0.0, 0.0), (100.0, 0.0), (100.0, 100.0)], [0.0, 0.0, 100.0, 100.0]),
        ("bezierTools calcCubicBounds, an arch", &[(0.0, 0.0), (25.0, 100.0), (75.0, 100.0), (100.0, 0.0)], [0.0, 0.0, 100.0, 75.0]),
        ("bezierTools calcCubicBounds, a quarter", &[(0.0, 0.0), (50.0, 0.0), (100.0, 50.0), (100.0, 100.0)], [0.0, 0.0, 100.0, 100.0]),
        ("bezierTools calcCubicBounds, a loop", &[(50.0, 0.0), (0.0, 100.0), (100.0, 100.0), (50.0, 0.0)], [35.566_243, 0.0, 64.433_757, 75.0]),
    ];
    for (name, of, [x0, y0, x1, y1]) in lists {
        cases.add(name, move || {
            let b = piece(of).bounds().ok_or("no bounds")?;
            near(&[(b.x0, b.y0), (b.x1, b.y1)], &[(x0, y0), (x1, y1)], 1e-6)
        });
    }
    let line: &'static [P] = &[(0.0, 10.0), (200.0, 100.0)];
    let quad: &'static [P] = &[(0.0, 10.0), (100.0, 100.0), (200.0, 50.0)];
    let cube: &'static [P] = &[(0.0, 10.0), (100.0, 100.0), (200.0, 100.0), (300.0, 0.0)];
    for (kind, of, middle) in [("a line", line, (100.0, 55.0)), ("a quadratic", quad, (100.0, 65.0)), ("a cubic", cube, (150.0, 76.25))] {
        for (t, want) in [(0.0, of[0]), (0.5, middle), (1.0, of[of.len() - 1])] {
            cases.add(format!("bezierTools segmentPointAtT {t} on {kind}"), move || equal(xy(piece(of).eval(t)), want));
        }
    }
}

/// `p` cut at each of the parameters `ts` of the whole piece, which increase.
fn cut(p: Piece, ts: &[f64]) -> Vec<Piece> {
    let (mut out, mut rest, mut from) = (Vec::new(), p, 0.0);
    for &t in ts {
        let (before, after) = rest.split((t - from) / (1.0 - from));
        out.push(before);
        (rest, from) = (after, t);
    }
    out.push(rest);
    out
}

/// `p` cut where it crosses the line at `at`, across the whole plane.
fn cut_where(p: Piece, at: f64, horizontal: bool) -> Vec<Piece> {
    let far = 10_000.0;
    let line = if horizontal { Line::new((-far, at), (far, at)) } else { Line::new((at, -far), (at, far)) };
    let mut ts: Vec<f64> = line_piece_crossings(&p, line).into_iter().map(|(t, _)| t).filter(|t| *t > 1e-9 && *t < 1.0 - 1e-9).collect();
    ts.sort_by(f64::total_cmp);
    cut(p, &ts)
}

/// Are `got` the pieces `want`, and do they start and end exactly where `whole` does?
fn same_pieces(whole: &[P], got: &[Piece], want: &[&[P]]) -> Outcome {
    equal(got.len(), want.len())?;
    got.iter().zip(want).try_for_each(|(g, w)| near(&points(g), w, 1e-4))?;
    exact_ends(whole, got)
}

fn exact_ends(whole: &[P], got: &[Piece]) -> Outcome {
    let (first, last) = (points(&got[0]), points(&got[got.len() - 1]));
    equal((first[0], last[last.len() - 1]), (whole[0], whole[whole.len() - 1]))?;
    for pair in got.windows(2) {
        let (before, after) = (points(&pair[0]), points(&pair[1]));
        equal(before[before.len() - 1], after[0])?;
    }
    Ok(())
}

fn splits(cases: &mut Cases) {
    const ARCH: &[P] = &[(0.0, 0.0), (50.0, 100.0), (100.0, 0.0)];
    const WIDE_ARCH: &[P] = &[(0.0, 0.0), (25.0, 100.0), (75.0, 100.0), (100.0, 0.0)];
    let lists: [CutByLine; 12] = [
        (
            "bezierTools splitLine, a diagonal",
            &[(0.0, 0.0), (100.0, 100.0)],
            50.0,
            true,
            &[&[(0.0, 0.0), (50.0, 50.0)], &[(50.0, 50.0), (100.0, 100.0)]],
        ),
        ("bezierTools splitLine, at its end", &[(0.0, 0.0), (100.0, 100.0)], 100.0, true, &[&[(0.0, 0.0), (100.0, 100.0)]]),
        (
            "bezierTools splitLine, a level line by a vertical",
            &[(100.0, 0.0), (0.0, 0.0)],
            50.0,
            false,
            &[&[(100.0, 0.0), (50.0, 0.0)], &[(50.0, 0.0), (0.0, 0.0)]],
        ),
        (
            "bezierTools splitLine, a vertical line by a level",
            &[(0.0, 100.0), (0.0, 0.0)],
            50.0,
            true,
            &[&[(0.0, 100.0), (0.0, 50.0)], &[(0.0, 50.0), (0.0, 0.0)]],
        ),
        ("bezierTools splitLine, a level line by a level", &[(0.0, 100.0), (100.0, 100.0)], 50.0, true, &[&[(0.0, 100.0), (100.0, 100.0)]]),
        ("bezierTools splitQuadratic, beside it", ARCH, 150.0, false, &[ARCH]),
        (
            "bezierTools splitQuadratic, its middle",
            ARCH,
            50.0,
            false,
            &[&[(0.0, 0.0), (25.0, 50.0), (50.0, 50.0)], &[(50.0, 50.0), (75.0, 50.0), (100.0, 0.0)]],
        ),
        (
            "bezierTools splitQuadratic, a quarter",
            ARCH,
            25.0,
            false,
            &[&[(0.0, 0.0), (12.5, 25.0), (25.0, 37.5)], &[(25.0, 37.5), (62.5, 75.0), (100.0, 0.0)]],
        ),
        (
            "bezierTools splitQuadratic, level",
            ARCH,
            25.0,
            true,
            &[
                &[(0.0, 0.0), (7.32233, 14.64466), (14.64466, 25.0)],
                &[(14.64466, 25.0), (50.0, 75.0), (85.3553, 25.0)],
                &[(85.3553, 25.0), (92.6777, 14.64466), (100.0, 0.0)],
            ],
        ),
        ("bezierTools splitCubic, beside it", WIDE_ARCH, 150.0, false, &[WIDE_ARCH]),
        (
            "bezierTools splitCubic, its middle",
            WIDE_ARCH,
            50.0,
            false,
            &[&[(0.0, 0.0), (12.5, 50.0), (31.25, 75.0), (50.0, 75.0)], &[(50.0, 75.0), (68.75, 75.0), (87.5, 50.0), (100.0, 0.0)]],
        ),
        (
            "bezierTools splitCubic, level",
            WIDE_ARCH,
            25.0,
            true,
            &[
                &[(0.0, 0.0), (2.293792, 9.17517), (4.798045, 17.5085), (7.47414, 25.0)],
                &[(7.47414, 25.0), (31.2886, 91.6667), (68.7114, 91.6667), (92.5259, 25.0)],
                &[(92.5259, 25.0), (95.202, 17.5085), (97.7062, 9.17517), (100.0, 0.0)],
            ],
        ),
    ];
    for (name, whole, at, horizontal, want) in lists {
        cases.add(name, move || same_pieces(whole, &cut_where(piece(whole), at, horizontal), want));
    }
    let lists: [CutAt; 4] = [
        (
            "bezierTools splitQuadraticAtT, once",
            ARCH,
            &[0.5],
            &[&[(0.0, 0.0), (25.0, 50.0), (50.0, 50.0)], &[(50.0, 50.0), (75.0, 50.0), (100.0, 0.0)]],
        ),
        (
            "bezierTools splitQuadraticAtT, twice",
            ARCH,
            &[0.5, 0.75],
            &[&[(0.0, 0.0), (25.0, 50.0), (50.0, 50.0)], &[(50.0, 50.0), (62.5, 50.0), (75.0, 37.5)], &[(75.0, 37.5), (87.5, 25.0), (100.0, 0.0)]],
        ),
        (
            "bezierTools splitCubicAtT, once",
            WIDE_ARCH,
            &[0.5],
            &[&[(0.0, 0.0), (12.5, 50.0), (31.25, 75.0), (50.0, 75.0)], &[(50.0, 75.0), (68.75, 75.0), (87.5, 50.0), (100.0, 0.0)]],
        ),
        (
            "bezierTools splitCubicAtT, twice",
            WIDE_ARCH,
            &[0.5, 0.75],
            &[
                &[(0.0, 0.0), (12.5, 50.0), (31.25, 75.0), (50.0, 75.0)],
                &[(50.0, 75.0), (59.375, 75.0), (68.75, 68.75), (77.34375, 56.25)],
                &[(77.34375, 56.25), (85.9375, 43.75), (93.75, 25.0), (100.0, 0.0)],
            ],
        ),
    ];
    for (name, whole, ts, want) in lists {
        cases.add(name, move || same_pieces(whole, &cut(piece(whole), ts), want));
    }
    // The last point of the last piece is the segment's own, not one that rounding moved.
    const HOOK: &[P] = &[(-103.0, -231.0), (-61.0, -240.0), (-31.009, -245.0), (6.0, -245.0)];
    const TURN: &[P] = &[(69.996, 92.927), (286.522, 231.449), (-143.86, -158.184)];
    const DECIMAL_LINE: &[P] = &[(376.0, -481.6), (-408.3, 672.5)];
    for (name, whole, t) in [
        ("bezierTools splitCubicAtT_robustness", HOOK, 0.386_637),
        ("bezierTools splitQuadraticAtT_robustness", TURN, 0.142_99),
        ("ours: the parts of a line end where it does", DECIMAL_LINE, 0.386_637),
    ] {
        cases.add(name, move || exact_ends(whole, &cut(piece(whole), &[t])));
    }
    for (name, whole, at) in [("bezierTools splitQuadratic_robustness", TURN, -120.0), ("bezierTools splitCubic_robustness", HOOK, -98.8)] {
        cases.add(name, move || {
            let parts = cut_where(piece(whole), at, false);
            equal(parts.len(), 2)?;
            exact_ends(whole, &parts)
        });
    }
}

fn crossings(cases: &mut Cases) {
    cases.add("bezierTools intersections_straight_line", || {
        let curve = piece(&[(548.0, 183.0), (548.0, 289.0), (450.0, 366.0), (315.0, 366.0)]);
        let hits = line_piece_crossings(&curve, Line::new((330.0, 376.0), (330.0, 286.0)));
        let [(t, along)] = hits.as_slice() else { return Err(format!("{hits:?}")) };
        near(&[(curve.eval(*t).x, 0.0)], &[(330.0, 0.0)], 1e-6)?;
        ensure((0.0..=1.0).contains(along), || format!("{along}"))
    });
    cases.add("bezierTools collinear_vertical_lines_do_not_intersect", || {
        equal(piece_crossings(&piece(&[(310.0, 0.0), (310.0, 10.0)]), &piece(&[(310.0, 800.0), (310.0, 810.0)])), Vec::new())
    });
    cases.add("bezierTools intersections_linelike", || {
        let upright = piece(&[(0.0, 0.0), (0.0, 0.25), (0.0, 0.75), (0.0, 1.0)]);
        let level = piece(&[(0.0, 0.5), (0.25, 0.5), (0.75, 0.5), (1.0, 0.5)]);
        let hits = piece_crossings(&upright, &level);
        let [(t, _)] = hits.as_slice() else { return Err(format!("{hits:?}")) };
        near(&[xy(upright.eval(*t))], &[(0.0, 0.5)], 0.001)
    });
    cases.add("bezierTools linelike_curve_curve_regression", || {
        let level = piece(&[(330.0, -1.0), (337.0, -1.0), (344.0, -1.0), (351.0, -1.0)]);
        let curve = piece(&[(342.0, -13.0), (341.0, 57.0), (381.0, 146.0), (472.0, 151.0)]);
        let hits = piece_crossings(&level, &curve);
        let [(t, u)] = hits.as_slice() else { return Err(format!("{hits:?}")) };
        let apart = level.eval(*t).distance(curve.eval(*u));
        ensure(apart < 0.001, || format!("the two points are {apart} units apart"))
    });
}
