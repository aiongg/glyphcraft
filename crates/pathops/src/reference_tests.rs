//! The boolean operations against the cases of other projects' test suites. Every case has a name
//! and runs under its own time limit, and one report lists all that fail.
//!
//! The case names say where a case comes from. The shapes and the expected results are ported from:
//!
//! - skia-pathops (https://github.com/fonttools/skia-pathops), BSD 3-Clause License, Copyright (c)
//!   2011 Google Inc.: tests/operations_test.py and tests/pathops_test.py at commit c11e91f4;
//! - booleanOperations (https://github.com/typemytype/booleanOperations), MIT License, Copyright (c)
//!   2013 Frederik Berlaen: tests/test_BooleanGlyph.py at commit cd36c19a, whose shapes and results
//!   are read from `corpus/booleanoperations/tests/testData/test.ufo`;
//! - ufo2ft (https://github.com/googlefonts/ufo2ft), MIT License, Copyright (c) 2009 Type Supply LLC:
//!   the overlapping glyphs of tests/data/TestFont.ufo, with the results in
//!   TestFont-NoOverlaps-TTF.ttx (tests/integration_test.py), at commit 541fd0e8;
//! - fontTools (https://github.com/fonttools/fonttools), MIT License, Copyright (c) 2017 Just van
//!   Rossum: Tests/pens/{areaPen,pointInsidePen,reverseContourPen}_test.py and
//!   Tests/ttLib/removeOverlaps_test.py at the commit pinned in xtask/corpus.toml.
//!
//! Another engine's exact coordinates are no measure for ours. A result has to cover what the
//! expected one covers, with as many contours and on-curve nodes, and to start where the input did.
//! A result contour of ours never passes a point twice, so an expected contour that does counts as
//! several. The pairs of shapes without a named project are our own.

use std::time::Duration;

use glyphcraft_geom::{BezPath, Point, Shape, Vec2};

use crate::contour::Ring;
use crate::{
    BoolOp, Contour, Node, NodeKind, OpenPaths, OverlapOptions, PathOpError, boolean, contours_from_bez, coverage_difference, remove_overlap,
    run_with_time_limit, union,
};

/// Cases where we differ from the suite on purpose, with the reason. A case listed here that
/// passes is reported too.
const ACCEPTED: &[(&str, &str)] = &[
    (
        "booleanOperations rectOval union, starts",
        "the merged contour passes through the start of both inputs; ours keeps the first contour's, theirs the second's",
    ),
    (
        "booleanOperations rectOval_reversed union, starts",
        "one of the two results passes through both starts; ours keeps the first contour's, theirs the second's",
    ),
    (
        "fontTools pointInsidePen triangles, even-odd",
        "the pixel at (6.5, 2.5) lies on the left edge of the inner triangle; ours counts left and bottom edges as inside, theirs doesn't",
    ),
    (
        "fontTools reverseContourPen spline of off-curve nodes",
        "our contours need a start, so the implied point between the last and the first node becomes a node",
    ),
];

/// A case that runs longer than this hangs: each takes milliseconds.
const LIMIT: Duration = Duration::from_secs(10);
/// Samples along each side of the box around a result.
const SAMPLES: usize = 47;
/// How far, in units, an unrounded result may lie from where its inputs put it.
const EXACT: f64 = 0.01;
/// The same for a result on the unit grid.
const ON_GRID: f64 = 1.0;
/// Most difference of the areas, in square units, of a result and the expected one: the expected
/// coordinates are up to 0.01 units off along edges of up to 100 units.
const AREA_MARGIN: f64 = 2.0;

type Outcome = Result<(), String>;

#[derive(Default)]
struct Cases(Vec<(String, Box<dyn FnOnce() -> Outcome + Send>)>);

impl Cases {
    fn add(&mut self, name: impl Into<String>, case: impl FnOnce() -> Outcome + Send + 'static) {
        self.0.push((name.into(), Box::new(case)));
    }
}

#[test]
fn every_case_of_the_reference_suites_holds() {
    let mut cases = Cases::default();
    skia_pathops(&mut cases);
    boolean_operations(&mut cases);
    ufo2ft(&mut cases);
    remove_overlaps(&mut cases);
    areas(&mut cases);
    points_inside(&mut cases);
    reversed_contours(&mut cases);
    pairs(&mut cases);
    details(&mut cases);

    let total = cases.0.len();
    let mut names = std::collections::HashSet::new();
    let mut failures = Vec::new();
    for (name, case) in cases.0 {
        let outcome = run_with_time_limit(LIMIT, case).unwrap_or_else(|unfinished| Err(format!("{unfinished:?}")));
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

// Shapes in text: one word per node, `x,y` with `l`, `c` or `q` for the on-curve kinds.

fn contour(text: &str) -> Contour {
    let nodes = text.split_whitespace().map(|word| {
        let kinds = [('l', NodeKind::Line), ('c', NodeKind::Curve), ('q', NodeKind::QCurve)];
        let (xy, kind) = kinds.iter().find_map(|(end, kind)| Some((word.strip_suffix(*end)?, *kind))).unwrap_or((word, NodeKind::OffCurve));
        let (x, y) = xy.split_once(',').unwrap();
        Node::new(Point::new(x.parse().unwrap(), y.parse().unwrap()), kind)
    });
    Contour::new(true, nodes.collect())
}

fn open(text: &str) -> Contour {
    Contour { closed: false, ..contour(text) }
}

fn show(set: &[Contour]) -> String {
    let word = |n: &Node| {
        let kind = match n.kind {
            NodeKind::Line => "l",
            NodeKind::Curve => "c",
            NodeKind::QCurve => "q",
            NodeKind::OffCurve => "",
        };
        format!("{},{}{kind}", n.point.x, n.point.y)
    };
    let one = |c: &Contour| format!("[{}{}]", if c.closed { "" } else { "open " }, c.nodes.iter().map(word).collect::<Vec<_>>().join(" "));
    if set.is_empty() { "nothing".into() } else { set.iter().map(one).collect::<Vec<_>>().join(" ") }
}

// Operations and what is asked of their results.

fn ensure(holds: bool, why: impl FnOnce() -> String) -> Outcome {
    if holds { Ok(()) } else { Err(why()) }
}

fn merged(set: &[Contour], grid: f64) -> Result<Vec<Contour>, String> {
    remove_overlap(set, OverlapOptions { grid, open_paths: OpenPaths::Remove }).map_err(|e| e.to_string())
}

fn combined(a: &[Contour], b: &[Contour], op: BoolOp) -> Result<Vec<Contour>, String> {
    boolean(a, b, op, 0.0).map_err(|e| e.to_string())
}

fn beziers(set: &[Contour]) -> Result<Vec<BezPath>, String> {
    set.iter().map(|c| c.to_bez().map_err(|e| e.to_string())).collect()
}

fn on_curve(set: &[Contour]) -> Vec<Point> {
    set.iter().flat_map(|c| &c.nodes).filter(|n| n.on_curve()).map(|n| n.point).collect()
}

/// How many contours `set` makes when each one that comes back to a point is split there.
fn simple_contours(set: &[Contour]) -> usize {
    let mut count = 0;
    for c in set {
        let mut seen: Vec<(i64, i64)> = Vec::new();
        for p in on_curve(std::slice::from_ref(c)) {
            let key = ((p.x * 1e3).round() as i64, (p.y * 1e3).round() as i64);
            if let Some(at) = seen.iter().position(|k| *k == key) {
                count += 1;
                seen.truncate(at);
            }
            seen.push(key);
        }
        count += 1;
    }
    count
}

/// `got` has this many contours, none of which passes a point twice, and this many on-curve
/// nodes, give or take `margin`.
fn counted(got: &[Contour], contours: usize, nodes: usize, margin: usize) -> Outcome {
    ensure(simple_contours(got) == got.len(), || format!("a contour passes a point twice: {}", show(got)))?;
    ensure(got.len() == contours, || format!("{} contours instead of {contours}: {}", got.len(), show(got)))?;
    let found = on_curve(got).len();
    ensure(found.abs_diff(nodes) <= margin, || format!("{found} on-curve nodes instead of {nodes}: {}", show(got)))
}

/// `got` covers what `want` covers, with as many contours and nodes.
fn same_shape(got: &[Contour], want: &[Contour]) -> Outcome {
    // The engine may leave a node where two curves come close.
    let margin = usize::from(want.iter().flat_map(|c| &c.nodes).any(|n| n.kind != NodeKind::Line));
    counted(got, simple_contours(want), on_curve(want).len(), margin)?;
    let (g, w) = (beziers(got)?, beziers(want)?);
    let area = |set: &[BezPath]| set.iter().map(Shape::area).sum::<f64>();
    ensure((area(&g) - area(&w)).abs() <= AREA_MARGIN, || format!("the area is {} instead of {}: {}", area(&g), area(&w), show(got)))?;
    // Two sub-rows of a pixel: a flattened curve may cross the middle of a row a little later.
    let d = coverage_difference(&w, &g).map_err(|e| e.to_string())?;
    ensure(d.within(0.13, 0.005), || format!("{d:?}: {}", show(got)))
}

/// `got` covers exactly the points for which `wanted` holds, given whether `a` and `b` cover them
/// with the nonzero rule. A point within `reach` of an edge may fall on either side of it.
fn covers(a: &[Contour], b: &[Contour], wanted: fn(bool, bool) -> bool, got: &[Contour], reach: f64) -> Outcome {
    let (pa, pb, pg) = (beziers(a)?, beziers(b)?, beziers(got)?);
    let inside = |set: &[BezPath], p: Point| set.iter().map(|c| c.winding(p)).sum::<i32>() != 0;
    let Some(bounds) = pa.iter().chain(&pb).chain(&pg).map(Shape::bounding_box).reduce(|x, y| x.union(y)) else { return Ok(()) };
    for i in 0..SAMPLES {
        for j in 0..SAMPLES {
            let at = |k: usize| (k as f64 + 0.382) / SAMPLES as f64;
            let p = Point::new(bounds.x0 + bounds.width() * at(i), bounds.y0 + bounds.height() * at(j));
            let want = wanted(inside(&pa, p), inside(&pb, p));
            let near = [(0.0, 0.0), (reach, 0.0), (-reach, 0.0), (0.0, reach), (0.0, -reach)];
            ensure(near.iter().any(|&d| inside(&pg, p + Vec2::from(d)) == want), || {
                format!("({}, {}) is {}: {}", p.x, p.y, if want { "not covered" } else { "covered" }, show(got))
            })?;
        }
    }
    Ok(())
}

fn either(a: bool, b: bool) -> bool {
    a || b
}

fn rule(op: BoolOp) -> fn(bool, bool) -> bool {
    match op {
        BoolOp::Union => either,
        BoolOp::Difference => |a, b| a && !b,
        BoolOp::Intersection => |a, b| a && b,
        BoolOp::Exclusion => |a, b| a != b,
    }
}

fn starts(set: &[Contour]) -> Vec<Point> {
    set.iter().filter_map(|c| Ring::from_contour(c).ok()?.nodes.first().map(|r| r.node.point)).collect()
}

/// Each contour of `got` starts at the first input start it has a node at.
fn starts_kept(got: &[Contour], inputs: &[Contour]) -> Outcome {
    let starts = starts(inputs);
    for c in got {
        let nodes = on_curve(std::slice::from_ref(c));
        if let Some(start) = starts.iter().find(|s| nodes.contains(s)) {
            ensure(nodes.first() == Some(start), || format!("a contour does not start at {start:?}: {}", show(got)))?;
        }
    }
    Ok(())
}

/// `got` is one contour with the nodes of `want`, in its order, each within `reach`.
fn one_contour(got: &[Contour], want: &str, reach: f64) -> Outcome {
    let want = contour(want);
    let same = got.len() == 1
        && got.iter().all(|c| {
            c.closed
                && c.nodes.len() == want.nodes.len()
                && c.nodes.iter().zip(&want.nodes).all(|(x, y)| x.kind == y.kind && x.point.distance(y.point) <= reach)
        });
    ensure(same, || format!("{} instead of {}", show(got), show(std::slice::from_ref(&want))))
}

// The suites.

fn skia_pathops(cases: &mut Cases) {
    cases.add("skia-pathops intersection", || {
        let got = combined(&[contour("0,0l 0,10l 10,10l 10,0l")], &[contour("5,5l 5,15l 15,15l 15,5l")], BoolOp::Intersection)?;
        one_contour(&got, "5,5l 10,5l 10,10l 5,10l", 0.0)
    });
    let overlapping = || [contour("0,0l 10,0l 10,10l 0,10l"), contour("5,5l 15,5l 15,15l 5,15l")];
    cases.add("skia-pathops simplify", move || one_contour(&merged(&overlapping(), 1.0)?, "0,0l 10,0l 10,5l 15,5l 15,15l 5,15l 5,10l 0,10l", 0.0));
    cases.add("skia-pathops simplify, clockwise", move || {
        let got = merged(&overlapping(), 1.0)?.iter().map(Contour::reversed).collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
        one_contour(&got, "0,0l 0,10l 5,10l 5,15l 15,15l 15,5l 10,5l 10,0l", 0.0)
    });
    // The bottom edge runs on to the left and comes back: nothing is left of that part.
    const BLOCK: &str = "0.5,-22.5l -22.5,742.5l 742.5,742.5l 742.5,-22.5l -22.5,-22.5l";
    cases.add("skia-pathops resolve, an edge that turns back on itself", || {
        let block = [contour(BLOCK)];
        let got = merged(&block, 0.0)?;
        counted(&got, 1, 4, 0)?;
        starts_kept(&got, &block)?;
        covers(&block, &[], either, &got, EXACT)
    });
    // A tenth of the suite's coordinates, and a spike that ends at 900 instead of 77,366,988.8.
    const SPIKE: &str =
        "594,279l 594,216l 597,198l 568.8,900l 568.8,216l 568.8,243l 540,459l 522,459l 522,492l 518.2229,494.8328 516,499.2787 516,504c";
    cases.add("skia-pathops resolve, a spike through an edge", || {
        let shapes = [contour(BLOCK), contour(SPIKE)];
        let got = merged(&shapes, 0.0)?;
        ensure(simple_contours(&got) == got.len(), || format!("a contour passes a point twice: {}", show(&got)))?;
        covers(&shapes, &[], either, &got, EXACT)
    });
    cases.add("skia-pathops resolve, a spike out of range is refused", || {
        let shape = contour("5940,2790l 5940,2160l 5970,1980l 5688,773669888l 5688,2160l");
        let got = remove_overlap(&[shape], OverlapOptions::default());
        ensure(matches!(got, Err(PathOpError::OutOfRange(_))), || format!("{got:?}"))
    });
    // The last point of the second contour is one bit of a 32-bit float off its first.
    cases.add("skia-pathops duplicate start point", || {
        let six = [
            contour(
                "200,439.1008605957031c 200,519l 200,636 230,720 400,720c 531,720 564,686 582,603c 691,626l 664,757 581,810 401,810c \
                 181,810 100,696 100,519c 100,277l 100,102 190,-10 410,-10c 630,-10 700,115 700,250c 700,272l 700,419 601,500 401,500c \
                 300.55718994140625,500 237.6950225830078,478.8135986328125",
            ),
            contour(
                "200.0226287841797,272.184326171875l 201.24078369140625,357.3157043457031 251.83863830566406,410 400,410c \
                 550,410 600,356 600,269c 600,257l 600,179 580,78 410,78c \
                 242.3226318359375,78 201.1172637939453,156.8018035888672 200.0226287841797,272.1842956542969c",
            ),
        ];
        let got = merged(&six, 0.0)?;
        counted(&got, 2, 17, 0)?;
        starts_kept(&got, &six)?;
        covers(&six, &[], either, &got, EXACT)
    });
    cases.add("skia-pathops collinear start point", || {
        let bars = [
            contour("558,0l 550,0l 560.5702514648438,27.371334075927734l 568.5702514648438,27.371334075927734l"),
            contour("556,7l 553,0l 530.4398193359375,0l 532.6338500976562,7l"),
        ];
        let want = "558,0l 568.5702514648438,27.371334075927734l 560.5702514648438,27.371334075927734l 552.7032470703125,7l \
                    532.6338500976562,7l 530.4398193359375,0l";
        one_contour(&merged(&bars, 0.0)?, want, 2e-3)
    });
    // The suite draws it two units wide.
    cases.add("skia-pathops spline of off-curve nodes", || {
        let round = [contour(ROUND_OFF)];
        let explicit = beziers(&[contour(ROUND)])?;
        let drawn = beziers(&round)?;
        ensure(drawn == explicit, || format!("{drawn:?} instead of {explicit:?}"))?;
        let got = merged(&round, 0.0)?;
        one_contour(&got, "100,50q 100,100 0,100 0,0 100,0", 0.0)
    });
}

/// The contours of a GLIF file, from its `contour` and `point` elements.
fn glif(text: &str) -> Vec<Contour> {
    let node = |tag: &str| {
        let tag = tag.split_once('>').map_or(tag, |(t, _)| t);
        let value = |name: &str| Some(tag.split_once(&format!(" {name}=\""))?.1.split_once('"')?.0);
        let number = |name: &str| value(name).unwrap().parse::<f64>().unwrap();
        let kind = match value("type") {
            None => NodeKind::OffCurve,
            Some("line") => NodeKind::Line,
            Some("curve") => NodeKind::Curve,
            Some(other) => panic!("a point of type {other}"),
        };
        Node::new(Point::new(number("x"), number("y")), kind)
    };
    let one = |part: &str| {
        let part = part.split_once("</contour>").map_or(part, |(p, _)| p);
        Contour::new(true, part.split("<point").skip(1).map(node).collect())
    };
    text.split("<contour>").skip(1).map(one).collect()
}

/// The glyphs of a UFO layer folder, from its `contents.plist`.
fn layer(folder: &std::path::Path) -> Vec<(String, Vec<Contour>)> {
    let contents = std::fs::read_to_string(folder.join("contents.plist")).unwrap();
    let entry = |part: &str| {
        let (name, rest) = part.split_once("</key>").unwrap();
        let file = rest.split_once("<string>").unwrap().1.split_once("</string>").unwrap().0;
        (name.to_string(), glif(&std::fs::read_to_string(folder.join(file)).unwrap()))
    };
    contents.split("<key>").skip(1).map(entry).collect()
}

/// Every glyph of the suite's font. A union takes all its contours; the other operations take the
/// first one and the rest.
fn boolean_operations(cases: &mut Cases) {
    let font = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/booleanoperations/tests/testData/test.ufo");
    if !font.is_dir() {
        eprintln!("skipped: the cases of booleanOperations; its corpus is not fetched");
        return;
    }
    let glyphs = layer(&font.join("glyphs"));
    let before = cases.0.len();
    for method in ["union", "difference", "intersection", "xor"] {
        for (name, want) in layer(&font.join(format!("glyphs.{method}"))) {
            let drawn = glyphs.iter().find(|(n, _)| *n == name).unwrap().1.clone();
            if method != "union" && drawn.len() < 2 {
                continue;
            }
            let run = {
                let drawn = drawn.clone();
                move || -> Result<Vec<Contour>, String> {
                    let (a, b) = drawn.split_at(1);
                    match method {
                        "union" => merged(&drawn, 0.0),
                        "difference" => combined(a, b, BoolOp::Difference),
                        "intersection" => combined(a, b, BoolOp::Intersection),
                        // We have no operation of that name: it is what is in one of the two only.
                        _ => merged(&[combined(a, b, BoolOp::Difference)?, combined(b, a, BoolOp::Difference)?].concat(), 0.0),
                    }
                }
            };
            if method != "xor" {
                let (run, want, drawn) = (run.clone(), want.clone(), drawn.clone());
                cases.add(format!("booleanOperations {name} {method}, starts"), move || {
                    let got = run()?;
                    starts_kept(&got, &drawn)?;
                    let (ours, drawn) = (starts(&got), starts(&drawn));
                    let lost: Vec<Point> = starts(&want).into_iter().filter(|p| drawn.contains(p) && !ours.contains(p)).collect();
                    ensure(lost.is_empty(), || format!("no contour starts at {lost:?}: {}", show(&got)))
                });
            }
            cases.add(format!("booleanOperations {name} {method}"), move || same_shape(&run()?, &want));
        }
    }
    let added = cases.0.len() - before;
    cases.add("booleanOperations, every glyph is read", move || ensure(added == 82, || format!("{added} cases")));
}

fn ufo2ft(cases: &mut Cases) {
    const BOWL: &str = "-55,23c 454,23l 454,173 404,223 199,223c -5,223 -55,173";
    const LOW_BOWL: &str = "-55,-80c 454,-80l 454,69 404,119 199,119c -5,119 -55,69";
    // The glyph, its contours, how many the result has, and its on-curve points.
    let glyphs: [(&str, [&'static str; 2], usize, &'static str); 4] = [
        ("e", ["66,510l 194,75l 322,510l", BOWL], 1, "-55,23l 151,222l 66,510l 322,510l 237,222l 454,23l"),
        ("f", ["66,510l 322,510l 194,75l", BOWL], 2, "-55,23l 151,222l 66,510l 322,510l 237,222l 454,23l 199,223l 151,222l 194,75l 237,222l"),
        ("i", [LOW_BOWL, "66,0l 322,0l 194,510l"], 1, "-55,-80l 94,113l 194,510l 293,114l 454,-80l"),
        ("j", [LOW_BOWL, "66,230l 194,-280l 322,230l"], 1, "-55,-80l 95,113l 66,230l 322,230l 293,114l 454,-80l 244,-80l 194,-280l 144,-80l"),
    ];
    for (name, drawn, contours, points) in glyphs {
        cases.add(format!("ufo2ft removeOverlaps {name}"), move || {
            let drawn = drawn.map(contour);
            let got = merged(&drawn, 1.0)?;
            let want = on_curve(&[contour(points)]);
            counted(&got, contours, want.len(), 0)?;
            starts_kept(&got, &drawn)?;
            // The suite's curves are quadratic and up to a unit off the drawn ones.
            let ours = on_curve(&got);
            let missing: Vec<&Point> = want.iter().filter(|p| !ours.iter().any(|q| q.distance(**p) <= 1.5)).collect();
            ensure(missing.is_empty(), || format!("no node at {missing:?}: {}", show(&got)))?;
            covers(&drawn, &[], either, &got, ON_GRID)
        });
    }
}

/// A glyph of an instance of Noto Sans Ethiopic that Skia's engine fails on: two paths share a
/// stretch of the baseline, and a curve ends on it within a unit of the other path's corner.
fn remove_overlaps(cases: &mut Cases) {
    let shapes = || {
        [
            contour("550.461,0l 550.461,366.308l 713.229,366.308l 713.229,0l"),
            contour(
                "574.46,0l 574.46,276.231l 737.768,276.231l 820.075,276.231 859.806,242.654q 899.537,209.077 899.537,144.154q \
                 899.537,79 853.46,39.5q 807.383,0 712.383,0q",
            ),
        ]
    };
    for (name, grid, reach) in [("off the grid", 0.0, EXACT), ("on the grid", 1.0, ON_GRID)] {
        cases.add(format!("fontTools removeOverlaps shared baseline, {name}"), move || {
            let shapes = shapes();
            let got = merged(&shapes, grid)?;
            counted(&got, 1, 9, 1)?;
            starts_kept(&got, &shapes)?;
            covers(&shapes, &[], either, &got, reach)
        });
    }
}

fn areas(cases: &mut Cases) {
    const CUBIC: &str = "254,360c 771,367l 800,393 808,399 819,412c 818,388 774,138 489,145c 188,145 200,398 200,421c 209,409 220,394";
    const QUADRATIC: &str = "254,360q 771,367l 793,386 802,394q 811,402 819,412q 819,406 814,383.5q 809,361 796,330.5q 783,300 760.5,266.5q \
        738,233 701,205.5q 664,178 612,160.5q 560,143 489,145q 414,145 363,164q 312,183 280,211.5q 248,240 231.5,274.5q 215,309 208,339.5q \
        201,370 200.5,392.5q 200,415 200,421q 207,412 217.5,399q 228,386";
    for (name, shape, area) in [("cubic", CUBIC, 104_561.35), ("quadratic", QUADRATIC, 104_602.791_667)] {
        for (start, turn) in [("line first", 0), ("line last", 1)] {
            for (direction, sign) in [("clockwise", -1.0), ("counter-clockwise", 1.0)] {
                cases.add(format!("fontTools areaPen {name}, {direction}, {start}"), move || {
                    let mut c = contour(shape);
                    c.nodes.rotate_left(turn);
                    if sign > 0.0 {
                        c = c.reversed().map_err(|e| e.to_string())?;
                    }
                    let got = c.to_bez().map_err(|e| e.to_string())?.area();
                    ensure((got - sign * area).abs() < 1e-6, || format!("{got} instead of {}", sign * area))
                });
            }
        }
    }
}

/// The inside test every operation, stem search and measure rests on: `Shape::winding`.
fn points_inside(cases: &mut Cases) {
    // One character per unit square of a 10 × 5 field, from the bottom row up.
    type Picture = [&'static str; 5];
    let pictures: [(&str, [&'static str; 2], Picture, Picture); 3] = [
        (
            "triangles",
            ["0,0l 10,5l 10,0l", "9,1l 4,1l 9,4l"],
            [" *********", "   **    *", "     **  *", "       * *", "         *"],
            [" *********", "   *******", "     *****", "       ***", "         *"],
        ),
        (
            "cubics",
            ["0,0l 9,1 9,4 0,5c", "10,5l 1,4 1,1 10,0c"],
            ["***    ***", "****  ****", "***    ***", "****  ****", "***    ***"],
            ["***    ***", "**********", "**********", "**********", "***    ***"],
        ),
        (
            "quadratics",
            ["0,0l 15,2 0,5q", "10,5l -5,3 10,0q"],
            ["***     **", "****   ***", "***    ***", "***   ****", "**     ***"],
            ["***     **", "**********", "**********", "**********", "**     ***"],
        ),
    ];
    for (name, shapes, even_odd, nonzero) in pictures {
        for (rule, want) in [("even-odd", even_odd), ("nonzero", nonzero)] {
            cases.add(format!("fontTools pointInsidePen {name}, {rule}"), move || {
                let paths = beziers(&shapes.map(contour))?;
                let pixel = |x: u8, y: u8| {
                    let w: i32 = paths.iter().map(|p| p.winding(Point::new(f64::from(x) + 0.5, f64::from(y) + 0.5))).sum();
                    let inside = if rule == "even-odd" { w % 2 != 0 } else { w != 0 };
                    if inside { '*' } else { ' ' }
                };
                let got: Vec<String> = (0..5).map(|y| (0..10).map(|x| pixel(x, y)).collect()).collect();
                ensure(got == want, || format!("{got:?} instead of {want:?}"))
            });
        }
    }
    const HILL: &str = "969,230l 825,348 715,184 614,202c 614,160l 969,160l";
    const SQUARE: &str = "100,100l -100,100l -100,-100l 100,-100l";
    const CIRCLE: &str = "0,100c -55,100 -100,55 -100,0c -100,-55 -55,-100 0,-100c 55,-100 100,-55 100,0c 100,55 55,100";
    const DIAMOND: &str = "0,100l 100,0l 0,-100l -100,0l";
    let points: [(&str, &'static str, (f64, f64), i32); 25] = [
        ("fontTools pointInsidePen above a hill", HILL, (750.0, 295.0), 0),
        ("fontTools pointInsidePen in a hill", HILL, (835.0, 190.0), 1),
        ("fontTools pointInsidePen square", SQUARE, (0.0, 0.0), 1),
        ("fontTools pointInsidePen circle, upper half", CIRCLE, (50.0, 50.0), 1),
        ("fontTools pointInsidePen circle, lower half", CIRCLE, (50.0, -50.0), 1),
        ("fontTools pointInsidePen left of a diamond, at its side node", DIAMOND, (-200.0, 0.0), 0),
        ("fontTools pointInsidePen left of a diamond, at its top node", DIAMOND, (-200.0, 100.0), 0),
        ("fontTools pointInsidePen left of a diamond, at its bottom node", DIAMOND, (-200.0, -100.0), 0),
        ("fontTools pointInsidePen left of a diamond, between nodes", DIAMOND, (-200.0, 50.0), 0),
        (
            "fontTools pointInsidePen level with a flat top, whole units",
            "728,697l 504,699l 487,719 508,783 556,783c 718,783l 739,783 749,712 728,697c",
            (416.0, 783.0),
            0,
        ),
        (
            "fontTools pointInsidePen level with a flat top, fractions",
            "727.546875,697l 504.375,698.515625l 487.328125,719.359375 507.84375,783.140625 555.796875,783.140625c \
             717.96875,783.140625l 738.890625,783.140625 748.796875,711.5 727.546875,697c",
            (416.625, 783.140625),
            0,
        ),
        ("fontTools pointInsidePen level with a corner, whole units", "51,22l 51,74l 83,50l 83,49 82,48 82,47c", (21.0, 50.0), 0),
        (
            "fontTools pointInsidePen level with a corner, fractions",
            "51.25,21.859375l 51.25,73.828125l 82.5,50l 82.5,49.09375 82.265625,48.265625 82.234375,47.375c",
            (21.25, 50.0),
            0,
        ),
        // Left and bottom edges belong to a shape, right and top edges to its neighbour, so a
        // point on an edge that two shapes share is inside one of them.
        ("inside, left edge", SQUARE, (-100.0, 0.0), 1),
        ("inside, bottom edge", SQUARE, (0.0, -100.0), 1),
        ("inside, right edge", SQUARE, (100.0, 0.0), 0),
        ("inside, top edge", SQUARE, (0.0, 100.0), 0),
        ("inside, level with the side nodes of a circle", CIRCLE, (0.0, 0.0), 1),
        ("inside, right of a circle, level with its side nodes", CIRCLE, (150.0, 0.0), 0),
        ("inside, just below the top of a circle", CIRCLE, (0.0, 99.99), 1),
        ("inside, just above the top of a circle", CIRCLE, (0.0, 100.01), 0),
        ("inside, just above the bottom of a circle", CIRCLE, (0.0, -99.99), 1),
        ("inside, just below the bottom of a circle", CIRCLE, (0.0, -100.01), 0),
        ("inside, just within the left side of a circle", CIRCLE, (-99.99, 0.0), 1),
        ("inside, just outside the left side of a circle", CIRCLE, (-100.01, 0.0), 0),
    ];
    for (name, shape, at, want) in points {
        cases.add(name, move || {
            let got = contour(shape).to_bez().map_err(|e| e.to_string())?.winding(at.into());
            ensure(got == want, || format!("the winding is {got} instead of {want}"))
        });
    }
}

/// Where fontTools and skia-pathops reverse a contour of lines differently, ours does as
/// fontTools: the contour keeps its start.
fn reversed_contours(cases: &mut Cases) {
    let closed: [(&str, &'static str, &'static str); 14] = [
        ("lines", "0,0l 1,1l 2,2l 3,3l", "0,0l 3,3l 2,2l 1,1l"),
        ("three lines", "0,0l 1,1l 2,2l", "0,0l 2,2l 1,1l"),
        ("repeated start", "0,0l 0,0l 1,1l 2,2l", "0,0l 2,2l 1,1l 0,0l"),
        ("one line", "0,0l 1,1l", "0,0l 1,1l"),
        ("curves", "0,0c 1,1 2,2 3,3c 4,4 5,5", "0,0c 5,5 4,4 3,3c 2,2 1,1"),
        ("curves closed by a line", "0,0l 1,1 2,2 3,3c 4,4 5,5 6,6c", "0,0c 6,6l 5,5 4,4 3,3c 2,2 1,1"),
        ("a line before curves", "0,0l 1,1l 2,2 3,3 4,4c 5,5 6,6 7,7c", "0,0l 7,7l 6,6 5,5 4,4c 3,3 2,2 1,1c"),
        ("quadratics", "0,0q 1,1 2,2q 3,3", "0,0q 3,3 2,2q 1,1"),
        ("quadratics closed by a line", "0,0l 1,1 2,2q 3,3 4,4q", "0,0q 4,4l 3,3 2,2q 1,1"),
        ("a line before a quadratic", "0,0l 1,1l 2,2 3,3q", "0,0l 3,3l 2,2 1,1q"),
        ("a single node", "0,0l", "0,0l"),
        ("spline of off-curve nodes", "0,0 1,1 2,2", "0,0 2,2 1,1"),
        (
            "an o with repeated nodes",
            "848,348q 848,348l 848,526 649,704 449,704q 449,704 248,704 50,526 50,348q 50,348l 50,348 50,171 248,-3 449,-3q \
             449,-3 649,-3 848,171",
            "848,348l 848,171 649,-3 449,-3 449,-3q 248,-3 50,171 50,348 50,348q 50,348l 50,526 248,704 449,704 449,704q \
             649,704 848,526 848,348q",
        ),
        ("a line there and back with repeated nodes", "0,651l 0,101l 0,101l 0,651l", "0,651l 0,651l 0,101l 0,101l"),
    ];
    let reversed = |c: Contour, want: Contour| -> Outcome {
        let got = c.reversed().map_err(|e| e.to_string())?;
        ensure(got == want, || format!("{} instead of {}", show(&[got]), show(&[want])))
    };
    for (name, drawn, want) in closed {
        cases.add(format!("fontTools reverseContourPen {name}"), move || reversed(contour(drawn), contour(want)));
    }
    let opened: [(&str, &'static str, &'static str); 5] = [
        ("a single node", "0,0l", "0,0l"),
        ("a line", "0,0l 1,1l", "1,1l 0,0l"),
        ("a curve", "0,0l 1,1 2,2 3,3c", "3,3l 2,2 1,1 0,0c"),
        ("a curve and a line", "0,0l 1,1 2,2 3,3c 4,4l", "4,4l 3,3l 2,2 1,1 0,0c"),
        ("a line and a curve", "0,0l 1,1l 2,2 3,3 4,4c", "4,4l 3,3 2,2 1,1c 0,0l"),
    ];
    for (name, drawn, want) in opened {
        cases.add(format!("fontTools reverseContourPen open, {name}"), move || reversed(open(drawn), open(want)));
    }
    cases.add("a reversed spline of off-curve nodes covers the same", || {
        let round = [contour(ROUND_OFF)];
        let back = [contour(ROUND_OFF).reversed().map_err(|e| e.to_string())?];
        covers(&round, &[], either, &back, EXACT)?;
        let area = |set: &[Contour]| beziers(set).map(|p| p.iter().map(Shape::area).sum::<f64>());
        let (a, b) = (area(&round)?, area(&back)?);
        ensure((a + b).abs() < 1e-6, || format!("the areas are {a} and {b}"))
    });
}

// Our own pairs. Every contour runs counter-clockwise.

const SQUARE: &str = "0,0l 100,0l 100,100l 0,100l";
const OVAL: &str = "50,0c 78,0 100,22 100,50c 100,78 78,100 50,100c 22,100 0,78 0,50c 0,22 22,0";
/// [`OVAL`] moved right and up by half its size.
const OVAL_MOVED: &str = "100,50c 128,50 150,72 150,100c 150,128 128,150 100,150c 72,150 50,128 50,100c 50,72 72,50";
const ROUND: &str = "100,50q 100,100 50,100q 0,100 0,50q 0,0 50,0q 100,0";
/// [`ROUND`] with all its on-curve nodes implied.
const ROUND_OFF: &str = "100,100 0,100 0,0 100,0";

struct Pair {
    name: &'static str,
    a: &'static str,
    b: &'static str,
    /// Contours and on-curve nodes of the union, the difference and the intersection.
    union: (usize, usize),
    difference: (usize, usize),
    intersection: (usize, usize),
}

static PAIRS: [Pair; 18] = [
    Pair { name: "crossing squares", a: SQUARE, b: "50,50l 150,50l 150,150l 50,150l", union: (1, 8), difference: (1, 6), intersection: (1, 4) },
    Pair { name: "identical squares", a: SQUARE, b: SQUARE, union: (1, 4), difference: (0, 0), intersection: (1, 4) },
    Pair {
        name: "identical squares, other start",
        a: SQUARE,
        b: "100,100l 0,100l 0,0l 100,0l",
        union: (1, 4),
        difference: (0, 0),
        intersection: (1, 4),
    },
    Pair { name: "identical ovals", a: OVAL, b: OVAL, union: (1, 4), difference: (0, 0), intersection: (1, 4) },
    Pair {
        name: "identical ovals, other start",
        a: OVAL,
        b: "0,50c 0,22 22,0 50,0c 78,0 100,22 100,50c 100,78 78,100 50,100c 22,100 0,78",
        union: (1, 4),
        difference: (0, 0),
        intersection: (1, 4),
    },
    Pair { name: "a shared edge", a: SQUARE, b: "100,0l 200,0l 200,100l 100,100l", union: (1, 4), difference: (1, 4), intersection: (0, 0) },
    Pair {
        name: "part of an edge shared",
        a: SQUARE,
        b: "100,50l 200,50l 200,150l 100,150l",
        union: (1, 8),
        difference: (1, 4),
        intersection: (0, 0),
    },
    Pair { name: "a shared corner", a: SQUARE, b: "100,100l 200,100l 200,200l 100,200l", union: (2, 8), difference: (1, 4), intersection: (0, 0) },
    Pair {
        name: "slanted edges in line",
        a: "0,0l 100,0l 130,300l 30,300l",
        b: "10,100l 110,100l 150,500l 50,500l",
        union: (1, 4),
        difference: (1, 4),
        intersection: (1, 4),
    },
    Pair { name: "a square inside", a: SQUARE, b: "30,30l 60,30l 60,60l 30,60l", union: (1, 4), difference: (2, 8), intersection: (1, 4) },
    Pair { name: "a square around", a: "30,30l 60,30l 60,60l 30,60l", b: SQUARE, union: (1, 4), difference: (0, 0), intersection: (1, 4) },
    Pair { name: "a square inside on an edge", a: SQUARE, b: "0,20l 50,20l 50,80l 0,80l", union: (1, 4), difference: (1, 8), intersection: (1, 4) },
    Pair { name: "a bar across", a: SQUARE, b: "-50,40l 150,40l 150,60l -50,60l", union: (1, 12), difference: (2, 8), intersection: (1, 4) },
    Pair { name: "an oval touching an edge", a: OVAL, b: "100,0l 200,0l 200,100l 100,100l", union: (2, 8), difference: (1, 4), intersection: (0, 0) },
    Pair {
        name: "a quadratic round and a square",
        a: ROUND,
        b: "50,50l 150,50l 150,150l 50,150l",
        union: (1, 7),
        difference: (1, 5),
        intersection: (1, 3),
    },
    Pair { name: "a quadratic round and a cubic oval", a: ROUND, b: OVAL_MOVED, union: (1, 6), difference: (1, 4), intersection: (1, 2) },
    Pair { name: "identical splines of off-curve nodes", a: ROUND_OFF, b: ROUND_OFF, union: (1, 1), difference: (0, 0), intersection: (1, 1) },
    Pair { name: "a spline and the same with its nodes", a: ROUND_OFF, b: ROUND, union: (1, 4), difference: (0, 0), intersection: (1, 4) },
];

fn turned(text: &str, back: bool) -> Result<Contour, String> {
    let c = contour(text);
    if back { c.reversed().map_err(|e| e.to_string()) } else { Ok(c) }
}

fn pairs(cases: &mut Cases) {
    for pair in &PAIRS {
        let Pair { name, a, b, .. } = *pair;
        for (op, label, (contours, nodes)) in [
            (BoolOp::Union, "union", pair.union),
            (BoolOp::Difference, "difference", pair.difference),
            (BoolOp::Intersection, "intersection", pair.intersection),
        ] {
            for (back_a, back_b, which) in
                [(false, false, ""), (true, false, ", first reversed"), (false, true, ", second reversed"), (true, true, ", both reversed")]
            {
                cases.add(format!("{name}, {label}{which}"), move || {
                    let (a, b) = ([turned(a, back_a)?], [turned(b, back_b)?]);
                    let got = combined(&a, &b, op)?;
                    counted(&got, contours, nodes, 0)?;
                    starts_kept(&got, &[a.clone(), b.clone()].concat())?;
                    covers(&a, &b, rule(op), &got, EXACT)
                });
            }
        }
        // In one layer the direction counts: an overlap of opposite contours is empty.
        cases.add(format!("{name}, overlap removed"), move || {
            let got = merged(&[contour(a), contour(b)], 0.0)?;
            counted(&got, pair.union.0, pair.union.1, 0)?;
            covers(&[contour(a)], &[contour(b)], either, &got, EXACT)
        });
        cases.add(format!("{name}, overlap of opposite directions removed"), move || {
            let got = merged(&[contour(a), turned(b, true)?], 0.0)?;
            ensure(simple_contours(&got) == got.len(), || format!("a contour passes a point twice: {}", show(&got)))?;
            covers(&[contour(a)], &[contour(b)], |a, b| a != b, &got, EXACT)
        });
    }
    // What is cut off and what is left share edges the engine made, and make the whole again.
    for (name, a, b) in [
        ("two squares", SQUARE, "50,50l 150,50l 150,150l 50,150l"),
        ("an oval and a slanted bar", OVAL, "20,-50l 60,-50l 90,150l 50,150l"),
        ("two ovals", OVAL, "80,40c 108,40 130,62 130,90c 130,118 108,140 80,140c 52,140 30,118 30,90c 30,62 52,40"),
        ("a quadratic round and an oval", ROUND, "80,40c 108,40 130,62 130,90c 130,118 108,140 80,140c 52,140 30,118 30,90c 30,62 52,40"),
    ] {
        cases.add(format!("{name}, the parts make the whole"), move || {
            let (a, b) = ([contour(a)], [contour(b)]);
            let parts = [combined(&a, &b, BoolOp::Difference)?, combined(&a, &b, BoolOp::Intersection)?].concat();
            let got = merged(&parts, 1.0)?;
            ensure(got.len() == 1, || format!("{} contours instead of 1: {}", got.len(), show(&got)))?;
            covers(&a, &[], either, &got, ON_GRID)
        });
    }
}

fn details(cases: &mut Cases) {
    cases.add("a repeated start point", || {
        let got = merged(&[contour("0,0l 0,0l 100,0l 100,100l 0,100l")], 0.0)?;
        one_contour(&got, SQUARE, 0.0)
    });
    cases.add("a repeated start point on a curve", || {
        let oval = [contour("50,0c 50,0l 78,0 100,22 100,50c 100,78 78,100 50,100c 22,100 0,78 0,50c 0,22 22,0")];
        let got = merged(&oval, 0.0)?;
        counted(&got, 1, 4, 0)?;
        starts_kept(&got, &oval)?;
        covers(&oval, &[], either, &got, EXACT)
    });
    // booleanOperations refuses quadratic contours (test_unsupported_qcurve); ours keeps them.
    cases.add("a quadratic segment along a line", || {
        let shape = "0,0l 100,0l 100,100l 50,100 0,100q";
        one_contour(&merged(&[contour(shape)], 1.0)?, shape, 0.0)
    });
    // The stem was moved by half a thousandth of a unit: its bottom corners are almost on the
    // sides of the descender. Nothing of the joint is left.
    cases.add("almost collinear points left by a move", || {
        let shapes = [contour("0,-200l 100,-200l 100,50l 0,50l"), contour("0.0005,0l 100.0005,0l 100.0005,500l 0.0005,500l")];
        let got = merged(&shapes, 1.0)?;
        one_contour(&got, "0,-200l 100,-200l 100,500l 0,500l", EXACT)
    });
    let bar = "50,20l 150,20l 150,80l 50,80l";
    for (name, shape) in [
        ("a tiny segment under a bar", "0,0l 100,0l 100,50l 100.02,50.02l 100,100l 0,100l"),
        ("tiny handles under a bar", "0,0l 100,0l 100,0.01 100,99.99 0,100c"),
        ("a handle on its node under a bar", "0,0l 100,0l 100,0 100,100 0,100c"),
    ] {
        for (op, label) in [(BoolOp::Union, "union"), (BoolOp::Difference, "difference"), (BoolOp::Intersection, "intersection")] {
            cases.add(format!("{name}, {label}"), move || {
                let (a, b) = ([contour(shape)], [contour(bar)]);
                let got = combined(&a, &b, op)?;
                ensure(got.len() == 1, || format!("{} contours instead of 1: {}", got.len(), show(&got)))?;
                covers(&a, &b, rule(op), &got, EXACT)
            });
        }
    }
    cases.add("open contours of both sets follow the result", || {
        let (first, second) = (open("20,-10l 20,110l"), open("-10,70l 40,90 80,90 110,70c"));
        let got = combined(&[first.clone(), contour(SQUARE)], &[contour(bar), second.clone()], BoolOp::Difference)?;
        let [cut, rest @ ..] = got.as_slice() else { return Err("nothing is left".into()) };
        counted(std::slice::from_ref(cut), 1, 8, 0)?;
        ensure(rest == [first, second], || show(&got))
    });
    cases.add("an open path is refused", || {
        let path = open("0,0l 100,0l 100,100l").to_bez().map_err(|e| e.to_string())?;
        ensure(contours_from_bez(&path).iter().all(|c| !c.closed), || format!("{path:?}"))?;
        let got = union(&[path]);
        ensure(matches!(got, Err(PathOpError::OpenPath)), || format!("{got:?}"))
    });
}
