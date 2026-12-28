//! What `audit.fix` may not do to a drawing: leave more faults than there were, or show another shape than the one a
//! person drew. Fixtures are built in code.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_audit::{CHECKS, CheckGroup, CheckScope};
use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Dimension, Shape};
use glyphcraft_geom::{BezPath, ParamCurve as _, ParamCurveNearest as _, Shape as _};
use glyphcraft_model::PerAxis;
use glyphcraft_testkit::rect;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn line(x: f64, y: f64) -> Value {
    json!({"x": x, "y": y})
}

fn curve(x: f64, y: f64) -> Value {
    json!({"x": x, "y": y, "type": "curve"})
}

fn off(x: f64, y: f64) -> Value {
    json!({"x": x, "y": y, "type": "offcurve"})
}

/// An oval as the tool draws it, counter-clockwise from its rightmost point.
fn oval(rx: f64, ry: f64) -> Value {
    let (x, y, kx, ky) = (300.0, 250.0, rx * 0.55, ry * 0.55);
    json!([
        curve(x + rx, y),
        off(x + rx, y + ky),
        off(x + kx, y + ry),
        curve(x, y + ry),
        off(x - kx, y + ry),
        off(x - rx, y + ky),
        curve(x - rx, y),
        off(x - rx, y - ky),
        off(x - kx, y - ry),
        curve(x, y - ry),
        off(x + kx, y - ry),
        off(x + rx, y - ky)
    ])
}

fn reversed(nodes: Value) -> Value {
    let Value::Array(mut nodes) = nodes else { panic!("a list of nodes") };
    nodes.reverse();
    Value::Array(nodes)
}

fn draw(paths: &[Value]) -> Session {
    let mut s = Session::with_document();
    for nodes in paths {
        run(&mut s, "path.addPath", json!({"glyph": "o", "nodes": nodes, "closed": true}));
    }
    s
}

fn paths(s: &Session) -> Vec<BezPath> {
    let layer = &s.font().unwrap().glyph("o").unwrap().layers[0];
    layer.shapes.iter().filter_map(|x| if let Shape::Path(p) = x { p.to_bez().ok() } else { None }).collect()
}

/// The results of the outline checks on the glyph.
fn faults(s: &mut Session) -> Vec<String> {
    let r = run(s, "audit.run", json!({"scope": ["source"], "groups": ["outlines"], "glyphs": ["o"]}));
    r["results"].as_array().unwrap().iter().map(|x| x["check"].as_str().unwrap().to_string()).collect()
}

fn undo_steps(s: &Session) -> usize {
    s.doc().unwrap().history.undo.len()
}

fn covers(paths: &[BezPath], x: f64, y: f64) -> bool {
    paths.iter().map(|p| p.winding((x, y).into())).sum::<i32>() != 0
}

/// Two ovals, both drawn the same way round, are an o whose hole runs the wrong way. They don't overlap, and the repair
/// opens the hole, whichever checks are asked for and however far a fix may go.
#[test]
fn a_hole_that_runs_the_wrong_way_opens_and_never_melts() {
    for select in [
        json!({"glyphs": ["o"], "groups": ["outlines"]}),
        json!({"glyphs": ["o"], "groups": ["outlines"], "safeOnly": false}),
        json!({"glyphs": ["o"], "checks": ["check.outlines.overlap", "check.outlines.pathDirection"]}),
        json!({"glyphs": ["o"], "checks": ["check.outlines.pathDirection"], "safeOnly": false}),
    ] {
        let mut s = draw(&[oval(250.0, 260.0), oval(160.0, 180.0)]);
        assert_eq!(faults(&mut s), ["check.outlines.pathDirection"]);
        assert!(covers(&paths(&s), 300.0, 250.0), "the hole is filled");
        let steps = undo_steps(&s);
        let r = run(&mut s, "audit.fix", select.clone());
        let after = paths(&s);
        assert_eq!(after.len(), 2, "{select}: {r}");
        assert!(!covers(&after, 300.0, 250.0) && covers(&after, 80.0, 250.0), "{select}: {r}");
        assert_eq!(faults(&mut s), [""; 0], "{select}");
        assert_eq!(undo_steps(&s), steps + 1, "one step takes it all back");
        run(&mut s, "edit.undo", json!({}));
        assert!(covers(&paths(&s), 300.0, 250.0));
    }
    // The overlap check alone finds nothing to do.
    let mut s = draw(&[oval(250.0, 260.0), oval(160.0, 180.0)]);
    let r = run(&mut s, "audit.fix", json!({"checks": ["check.outlines.overlap"], "safeOnly": false}));
    assert_eq!((&r["applied"], paths(&s).len()), (&json!([]), 2));
}

/// A line with a thickness is meant to be open, and draws no inside whose direction or overlaps count.
#[test]
fn a_line_with_a_thickness_is_no_fault() {
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "o", "nodes": [line(50.0, 500.0), line(250.0, 0.0), line(450.0, 500.0)], "closed": false}));
    assert_eq!(faults(&mut s), ["check.outlines.openPath"], "without a thickness it is left out of the files");
    let thick = |s: &mut Session, width: f64| {
        s.edit("thickness", |font| {
            for shape in &mut font.glyph_mut("o")?.layers[0].shapes {
                if let Shape::Path(p) = shape {
                    p.info.attrs.stroke_width = Some(Dimension::Number(width));
                }
            }
            Ok(())
        })
        .unwrap();
    };
    thick(&mut s, 60.0);
    // Two closed ones, one in the other, both the same way round.
    run(&mut s, "path.addPath", json!({"glyph": "o", "nodes": oval(250.0, 260.0), "closed": true}));
    run(&mut s, "path.addPath", json!({"glyph": "o", "nodes": oval(160.0, 180.0), "closed": true}));
    thick(&mut s, 60.0);
    assert_eq!(faults(&mut s), [""; 0]);
    let before = s.font().unwrap().glyph("o").unwrap().layers.clone();
    let r = run(&mut s, "audit.fix", json!({"glyphs": ["o"], "groups": ["outlines"], "safeOnly": false}));
    assert_eq!(s.font().unwrap().glyph("o").unwrap().layers, before, "{r}");
    // A width of 0 is no thickness.
    thick(&mut s, 0.0);
    assert!(faults(&mut s).contains(&"check.outlines.openPath".to_string()));
}

/// Whatever one of the safe repairs is given, alone or with all the others, there are no more faults afterwards and the
/// letter shows the same; only a wrong direction changes what shows, by opening the hole.
#[test]
fn no_safe_repair_leaves_more_faults_or_another_shape() {
    // Bends so slight that a point at each turn or extreme makes more faults than it repairs.
    let wobble = json!([line(0.0, 0.0), off(33.0, 2.0), off(67.0, -2.0), curve(100.0, 0.0), line(100.0, 300.0), line(0.0, 300.0)]);
    let wavy = json!([
        line(0.0, 0.0),
        line(80.0, 0.0),
        off(83.0, 30.0),
        off(78.0, 60.0),
        curve(80.0, 90.0),
        off(84.0, 200.0),
        off(77.0, 350.0),
        curve(80.0, 500.0),
        line(0.0, 500.0)
    ]);
    let drawings: [(&str, Vec<Value>); 9] = [
        ("wobble", vec![wobble.clone()]),
        ("wavy", vec![wavy]),
        ("ring", vec![oval(250.0, 260.0), reversed(oval(160.0, 180.0))]),
        ("filled ring", vec![oval(250.0, 260.0), oval(160.0, 180.0)]),
        ("crossing", vec![rect(0.0, 0.0, 300.0, 300.0), rect(200.0, 200.0, 500.0, 500.0)]),
        // Where the two cross nothing shows, since they run different ways.
        ("crossing the other way", vec![rect(0.0, 0.0, 300.0, 300.0), reversed(rect(200.0, 200.0, 500.0, 500.0))]),
        ("twice", vec![rect(0.0, 0.0, 300.0, 300.0), rect(0.0, 0.0, 300.0, 300.0)]),
        // One takes the other away: nothing shows, and without the copy a square would.
        ("twice the other way", vec![rect(0.0, 0.0, 300.0, 300.0), reversed(rect(0.0, 0.0, 300.0, 300.0))]),
        ("points on points", vec![json!([line(0.0, 0.0), line(300.0, 0.0), line(300.0, 0.0), line(300.0, 300.0), line(0.0, 300.0)]), wobble]),
    ];
    let safe: Vec<&str> = CHECKS
        .iter()
        .filter(|c| c.group == CheckGroup::Outlines && c.scope == CheckScope::Layer && c.fix.is_some_and(|f| f.safe))
        .map(|c| c.id)
        .collect();
    assert!(safe.contains(&"check.outlines.pathDirection") && safe.contains(&"check.outlines.inflections"), "{safe:?}");
    for (name, drawing) in &drawings {
        for checks in safe.iter().map(|id| vec![*id]).chain([safe.clone()]) {
            let mut s = draw(drawing);
            let (before, there) = (faults(&mut s), paths(&s));
            let r = run(&mut s, "audit.fix", json!({"checks": checks}));
            let (after, now) = (faults(&mut s), paths(&s));
            assert!(after.len() <= before.len(), "{name}, {checks:?}: {before:?} became {after:?}\n{r}");
            let turned = r["applied"].as_array().unwrap().iter().any(|a| a["command"] == "path.reverseContours");
            let off = glyphcraft_pathops::coverage_difference(&there, &now).unwrap();
            // Half a unit along an edge is what rounding a new point to the grid can move it by.
            assert!(turned || off.total <= 300.0, "{name}, {checks:?}: {} square units show otherwise\n{r}", off.total);
        }
    }
}

/// How far the outlines `a` and `b` are apart where they are farthest.
fn apart(a: &[BezPath], b: &[BezPath]) -> f64 {
    let one_way = |a: &[BezPath], b: &[BezPath]| {
        let points = a.iter().flat_map(|p| p.segments()).flat_map(|seg| (0..=50).map(move |i| seg.eval(f64::from(i) / 50.0)));
        let nearest = |p| b.iter().flat_map(|q| q.segments()).map(|seg| seg.nearest(p, 1e-6).distance_sq.sqrt()).fold(f64::INFINITY, f64::min);
        points.map(nearest).fold(0.0, f64::max)
    };
    one_way(a, b).max(one_way(b, a))
}

/// Draws `nodes`, has the one result of `check` repaired, and looks that none is left and the outline is less than `limit`
/// units from where it was.
fn is_repaired(check: &str, nodes: Value, limit: f64) {
    let mut s = draw(&[nodes]);
    let select = json!({"checks": [check], "glyphs": ["o"]});
    let found = run(&mut s, "audit.run", select.clone());
    assert_eq!(found["results"].as_array().unwrap().len(), 1, "{found}");
    let there = paths(&s);
    let r = run(&mut s, "audit.fix", json!({"checks": [check], "glyphs": ["o"], "safeOnly": false}));
    assert_eq!(r["applied"].as_array().unwrap().len(), 1, "{r}");
    let left = run(&mut s, "audit.run", select);
    assert_eq!(left["results"], json!([]), "{r}");
    let moved = apart(&there, &paths(&s));
    assert!(moved < limit, "the outline moved by {moved}");
}

/// The bend is highest (1.583) between two of the points at which a curve is measured in 24 steps. A repair that measures at
/// other points than the check finds it higher than reported and leaves the curve.
#[test]
fn an_almost_straight_curve_that_is_reported_becomes_a_line() {
    let nodes = json!([line(0.0, 0.0), off(30.0, 3.0), off(70.0, 1.0), curve(100.0, 0.0), line(100.0, -300.0), line(0.0, -300.0)]);
    is_repaired("check.outlines.almostStraightCurve", nodes, 2.0);
}

/// The curve at the bottom turns at (140, -45), halfway along. The one at the top turns 4.5 units before its end, where a node
/// would crowd the one there: none is added, so none may be reported missing.
#[test]
fn a_missing_extreme_that_is_reported_gets_its_node() {
    let nodes =
        json!([curve(0.0, 0.0), off(0.0, 150.0), off(270.0, 208.0), curve(280.0, 200.0), line(280.0, 0.0), off(200.0, -60.0), off(80.0, -60.0)]);
    is_repaired("check.outlines.missingExtremes", nodes, 0.5);
}

/// What is taken back is listed with the reason, and nothing of it stays: no change, no copy of the layer, no undo step.
#[test]
fn a_repair_that_makes_more_faults_is_taken_back_and_says_so() {
    let mut s = draw(&[json!([line(0.0, 0.0), off(33.0, 2.0), off(67.0, -2.0), curve(100.0, 0.0), line(100.0, 300.0), line(0.0, 300.0)])]);
    let before = serde_json::to_value(s.font().unwrap()).unwrap();
    let steps = undo_steps(&s);
    for safe in [true, false] {
        let r = run(&mut s, "audit.fix", json!({"checks": ["check.outlines.inflections"], "safeOnly": safe}));
        assert_eq!((&r["applied"], &r["backups"]), (&json!([]), &json!([])), "{r}");
        assert_eq!(r["skipped"].as_array().unwrap().len(), 1, "{r}");
        assert_eq!((&r["skipped"][0]["takenBack"], &r["skipped"][0]["check"]), (&json!("faults"), &json!("check.outlines.inflections")), "{r}");
        assert_eq!(serde_json::to_value(s.font().unwrap()).unwrap(), before);
        assert_eq!(undo_steps(&s), steps);
    }
}

/// Points are added weight by weight. When one weight has none to add, its points would no longer match the other's.
#[test]
fn a_repair_that_stops_the_weights_from_blending_is_taken_back() {
    use glyphcraft_engine::model::{Axis, Layer, Master, Node, NodeKind, Path};
    use std::sync::Arc;
    let bowl = |points: [(f64, f64); 6]| {
        let kinds = [NodeKind::Line, NodeKind::Line, NodeKind::OffCurve, NodeKind::OffCurve, NodeKind::Curve, NodeKind::Line];
        Shape::Path(Path::new(true, points.iter().zip(kinds).map(|(&(x, y), kind)| Node::new(x, y, kind)).collect()))
    };
    // The bowl reaches out beyond its ends.
    let round = bowl([(0.0, 0.0), (100.0, 0.0), (200.0, 0.0), (200.0, 200.0), (100.0, 200.0), (0.0, 200.0)]);
    // This one has its extremes at its ends.
    let flat = bowl([(0.0, 0.0), (100.0, 0.0), (140.0, 40.0), (180.0, 120.0), (200.0, 200.0), (0.0, 200.0)]);
    for (bold, mended) in [(round.clone(), 2), (flat, 0)] {
        let mut s = Session::with_document();
        s.edit("setup", |font| {
            font.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Default::default() }].into();
            let masters = Arc::make_mut(&mut font.masters);
            masters.truncate(1);
            masters[0].location = PerAxis::as_read(vec![400.0]);
            masters.push(Master { id: "m02".into(), name: "Bold".into(), location: PerAxis::as_read(vec![700.0]), ..Default::default() });
            // Both masters count when a style between them, or the variable font, needs them.
            let first = masters[0].id.clone();
            let mut glyph = font.glyph_mut("o")?;
            let (mut a, mut b) = (Layer::new(&first, 600.0), Layer::new("m02", 600.0));
            a.shapes = vec![round.clone()];
            b.shapes = vec![bold.clone()];
            glyph.layers = vec![a, b];
            Ok(())
        })
        .unwrap();
        let r = run(&mut s, "audit.fix", json!({"checks": ["check.outlines.missingExtremes"], "glyphs": ["o"]}));
        assert_eq!(r["applied"].as_array().unwrap().len(), mended, "{r}");
        if mended == 0 {
            assert_eq!(r["skipped"][0]["takenBack"], "blending", "{r}");
        }
    }
}

/// The light weight has a node in the middle of a straight side. Without it the weights would no longer match, so that tidying is
/// taken back. Where another contour lies over the node in both weights, uniting them settles the fault, and nothing is left to
/// tell of.
#[test]
fn a_repair_that_was_taken_back_is_not_listed_when_a_later_step_settles_the_fault() {
    use glyphcraft_engine::model::{Axis, Layer, Master, Node, NodeKind, Path};
    use std::sync::Arc;
    let shape = |points: &[(f64, f64)]| Shape::Path(Path::new(true, points.iter().map(|&(x, y)| Node::new(x, y, NodeKind::Line)).collect()));
    let side = |x: f64| shape(&[(0.0, 0.0), (100.0, 0.0), (x, 150.0), (100.0, 300.0), (0.0, 300.0)]);
    for (from, united, listed) in [(50.0, 2, 0), (300.0, 0, 1)] {
        let other = shape(&[(from, 100.0), (from + 150.0, 100.0), (from + 150.0, 200.0), (from, 200.0)]);
        let mut s = Session::with_document();
        s.edit("setup", |font| {
            font.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Default::default() }].into();
            let masters = Arc::make_mut(&mut font.masters);
            masters.truncate(1);
            masters[0].location = font.axes.at([400.0]);
            masters.push(Master { id: "m02".into(), name: "Bold".into(), location: font.axes.at([700.0]), ..Default::default() });
            let first = masters[0].id.clone();
            let mut glyph = font.glyph_mut("o")?;
            let (mut a, mut b) = (Layer::new(&first, 600.0), Layer::new("m02", 600.0));
            a.shapes = vec![side(100.0), other.clone()];
            b.shapes = vec![side(120.0), other.clone()];
            glyph.layers = vec![a, b];
            Ok(())
        })
        .unwrap();
        let checks = ["check.outlines.collinearLines", "check.outlines.overlap"];
        let r = run(&mut s, "audit.fix", json!({"checks": checks, "glyphs": ["o"]}));
        assert_eq!(r["applied"].as_array().unwrap().len(), united, "{r}");
        let back: Vec<(&Value, &Value)> = r["skipped"].as_array().unwrap().iter().map(|x| (&x["check"], &x["takenBack"])).collect();
        assert_eq!(back, vec![(&json!("check.outlines.collinearLines"), &json!("blending")); listed], "{r}");
    }
}

/// Rounding both weights makes the handles of the light one cross. There are no more faults than before, so the repair stays,
/// and the reply names the new one. The inflection that comes with it is a note, which is not named. In the second case
/// somebody ignores the new one, in the third the handles stay apart.
#[test]
fn a_repair_that_brings_up_another_fault_names_it() {
    use glyphcraft_engine::model::{Axis, Layer, Master, Node, NodeKind, Path};
    use std::sync::Arc;
    let arch = |a: (f64, f64), b: (f64, f64)| {
        let kinds = [NodeKind::Line, NodeKind::Line, NodeKind::Line, NodeKind::OffCurve, NodeKind::OffCurve, NodeKind::Curve];
        let points = [(0.0, -200.0), (100.0, -200.0), (100.0, 0.0), a, b, (0.0, 0.0)];
        Shape::Path(Path::new(true, points.into_iter().zip(kinds).map(|((x, y), kind)| Node::new(x, y, kind)).collect()))
    };
    let apart = arch((100.0, 55.4), (0.0, 55.4));
    let crossed = json!([{"glyph": "o", "check": "check.outlines.crossedHandles", "label": "Crossed handles", "before": 0, "after": 1}]);
    let cross = arch((0.0, 100.45), (50.6, 49.6));
    for (light, ignored, raised) in [(cross.clone(), false, crossed), (cross, true, json!([])), (apart.clone(), false, json!([]))] {
        let mut s = Session::with_document();
        s.edit("setup", |font| {
            font.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Default::default() }].into();
            let masters = Arc::make_mut(&mut font.masters);
            masters.truncate(1);
            masters[0].location = font.axes.at([400.0]);
            masters.push(Master { id: "m02".into(), name: "Bold".into(), location: font.axes.at([700.0]), ..Default::default() });
            let first = masters[0].id.clone();
            let mut glyph = font.glyph_mut("o")?;
            let (mut a, mut b) = (Layer::new(&first, 200.0), Layer::new("m02", 200.0));
            a.shapes = vec![light.clone()];
            b.shapes = vec![apart.clone()];
            glyph.layers = vec![a, b];
            Ok(())
        })
        .unwrap();
        if ignored {
            run(&mut s, "audit.ignoreIssue", json!({"check": "check.outlines.crossedHandles", "glyph": "o"}));
        }
        let r = run(&mut s, "audit.fix", json!({"checks": ["check.outlines.nodesOffGrid"], "glyphs": ["o"], "safeOnly": false}));
        assert_eq!(r["applied"].as_array().unwrap().len(), 2, "{r}");
        assert_eq!(r["raised"], raised, "{r}");
    }
}

/// Each of b and c has a component twice, which is repaired. A safe fix leaves the outline of c alone, whose nodes lie on
/// each other; b has no outline, so nothing of it stays.
#[test]
fn a_layer_with_components_is_listed_only_when_its_outline_has_a_fault() {
    use glyphcraft_engine::model::{Component, Node, NodeKind, Path};
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "a", "nodes": rect(0.0, 0.0, 300.0, 300.0)}));
    let twice = |x: f64| {
        let at = [(x, 0.0), (x, 0.0), (x + 300.0, 0.0), (x + 300.0, 300.0), (x, 300.0)];
        Shape::Path(Path::new(true, at.map(|(x, y)| Node::new(x, y, NodeKind::Line)).to_vec()))
    };
    s.edit("components", |font| {
        let part = || Shape::Component(Component::new("a", 0.0, 0.0));
        font.glyph_mut("b")?.layers[0].shapes = vec![part(), part()];
        font.glyph_mut("c")?.layers[0].shapes = vec![part(), part(), twice(600.0)];
        font.glyph_mut("o")?.layers[0].shapes = vec![twice(0.0)];
        Ok(())
    })
    .unwrap();
    let checks = ["check.components.duplicate", "check.outlines.coincidentPoints"];
    let r = run(&mut s, "audit.fix", json!({"checks": checks, "glyphs": ["b", "c", "o"]}));
    let done: Vec<&str> = r["applied"].as_array().unwrap().iter().map(|a| a["glyph"].as_str().unwrap()).collect();
    assert_eq!(done, ["b", "c", "o"], "{r}");
    let left: Vec<(&Value, &Value)> = r["skipped"].as_array().unwrap().iter().map(|x| (&x["glyph"], &x["held"])).collect();
    assert_eq!(left, [(&json!("c"), &json!("components"))], "{r}");
}
