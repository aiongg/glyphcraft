//! Strokes, masks and shape order (M3.11): Set Stroke, Expand Outline (one layer and all
//! masters), Mask, Shape Order, and the layer composite the canvas and export use.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::cmd::stroke::{CAP_AXIS_KEY, layer_outline};
use glyphcraft_engine::io::{SaveFormat, open, save};
use glyphcraft_engine::model::corner::{self, CornerHint, CornerTarget};
use glyphcraft_engine::model::nib::{self, Tip};
use glyphcraft_engine::model::{Component, Dimension, Family, Layer, Node, NodeKind, Path, Shape, ShapeAttrs};
use glyphcraft_geom::{BezPath, Point, Shape as _};
use glyphcraft_hinting::{Edge, NodeRef, PsHint, ps_hints, set_ps_hints};
use glyphcraft_testkit::temp_dir;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn layer(s: &Session, glyph: &str, id: &str) -> Layer {
    s.font().unwrap().glyph(glyph).unwrap().layer(id).unwrap().clone()
}

fn attrs(s: &Session, glyph: &str, shape: usize) -> ShapeAttrs {
    match &layer(s, glyph, "m01").shapes[shape] {
        Shape::Path(p) => p.info.attrs.clone(),
        other => panic!("not a path: {other:?}"),
    }
}

fn outline(s: &Session, glyph: &str) -> Vec<BezPath> {
    layer_outline(s.font().unwrap(), &layer(s, glyph, "m01")).unwrap()
}

fn area(paths: &[BezPath]) -> f64 {
    paths.iter().map(|p| p.area()).sum()
}

fn covers(paths: &[BezPath], x: f64, y: f64) -> bool {
    paths.iter().map(|p| p.winding(Point::new(x, y))).sum::<i32>() != 0
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.5
}

/// An open path from (0, 0) to (100, 0) in `glyph`'s first master layer.
fn add_line(s: &mut Session, glyph: &str) {
    run(s, "path.addPath", json!({"glyph": glyph, "closed": false, "nodes": [{"x": 0, "y": 0}, {"x": 100, "y": 0}]}));
}

fn lock(s: &mut Session, glyph: &str) {
    s.edit("Lock", |font| {
        font.glyph_mut(glyph)?.info.locked = true;
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_tip_goes_to_every_matching_master_with_its_own_sizes_in_one_step_of_undo() {
    let mut s = Session::with_document();
    run(&mut s, "font.master.add", json!({}));
    let ids: Vec<String> = s.font().unwrap().masters.iter().map(|m| m.id.clone()).collect();
    for id in &ids {
        run(&mut s, "path.addPath", json!({"glyph": "A", "layer": id, "closed": false, "nodes": [{"x": 0, "y": 0}, {"x": 0, "y": 700}]}));
    }
    let of = |s: &Session, id: &str| match &layer(s, "A", id).shapes[0] {
        Shape::Path(p) => {
            let (a, n) = (&p.info.attrs, nib::stored(&p.info.attrs));
            let number = |d: &Option<Dimension>| d.as_ref().and_then(Dimension::number);
            (number(&a.stroke_width), number(&a.stroke_height), n.angle, n.tip)
        }
        other => panic!("not a path: {other:?}"),
    };
    let set = |s: &mut Session, more: Value| {
        let mut params = json!({"glyph": "A", "layer": ids[0], "shapes": [0], "matchLayers": true});
        params.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        run(s, "path.setStroke", params)
    };
    set(&mut s, json!({"tip": "flat", "startWidths": {ids[0].clone(): 80, ids[1].clone(): 120}}));
    assert_eq!([of(&s, &ids[0]), of(&s, &ids[1])], [(Some(80.0), Some(20.0), 30.0, Tip::Flat), (Some(120.0), Some(30.0), 30.0, Tip::Flat)]);
    // From nib to nib the numbers stay.
    run(&mut s, "path.setStroke", json!({"glyph": "A", "layer": ids[1], "shapes": [0], "angle": 45, "height": 24}));
    set(&mut s, json!({"tip": "oval"}));
    assert_eq!([of(&s, &ids[0]), of(&s, &ids[1])], [(Some(80.0), Some(20.0), 30.0, Tip::Oval), (Some(120.0), Some(24.0), 45.0, Tip::Oval)]);
    set(&mut s, json!({"tip": "even"}));
    assert_eq!([of(&s, &ids[0]), of(&s, &ids[1])], [(Some(80.0), None, 0.0, Tip::Unstated), (Some(120.0), None, 0.0, Tip::Unstated)]);
    assert!(s.execute("path.setStroke", &json!({"glyph": "A", "layer": ids[0], "shapes": [0], "angle": 30})).is_err());
    set(&mut s, json!({"width": null}));
    assert_eq!([of(&s, &ids[0]).0, of(&s, &ids[1]).0], [None, None]);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!([of(&s, &ids[0]).0, of(&s, &ids[1]).0], [Some(80.0), Some(120.0)]);
}

#[test]
fn set_stroke_writes_the_attributes_and_width_null_removes_them() {
    let mut s = Session::with_document();
    add_line(&mut s, "A");
    let r = run(
        &mut s,
        "path.setStroke",
        json!({"glyph": "A", "shapes": [0], "width": 20, "position": 50, "join": "round", "capStart": "round", "capEnd": "axisAligned", "capAxis": "y", "fill": true}),
    );
    let st = &r["strokes"][0];
    assert_eq!((st["width"].as_f64(), st["position"].as_f64(), st["join"].as_str()), (Some(20.0), Some(50.0), Some("round")));
    assert_eq!((st["capStart"].as_str(), st["capEnd"].as_str(), st["capAxis"].as_str()), (Some("round"), Some("axisAligned"), Some("y")));
    let a = attrs(&s, "A", 0);
    assert_eq!(a.stroke_width, Some(Dimension::Number(20.0)));
    // The model stores the position from −1 (left) to 1 (right), whatever the source format.
    assert_eq!(a.stroke_pos, Some(Dimension::Number(0.5)));
    assert_eq!((a.line_join, a.line_cap_start, a.line_cap_end, a.fill), (Some(1), Some(1), Some(4), true));
    assert_eq!(a.extra.get(Family::Native, CAP_AXIS_KEY).and_then(|v| v.as_str()), Some("y"));

    // Keys not given keep their values.
    run(&mut s, "path.setStroke", json!({"glyph": "A", "shapes": [0], "height": 10, "capAxis": "auto"}));
    let a = attrs(&s, "A", 0);
    assert_eq!((a.stroke_width, a.stroke_height), (Some(Dimension::Number(20.0)), Some(Dimension::Number(10.0))));
    assert!(a.extra.get(Family::Native, CAP_AXIS_KEY).is_none());

    // Refusals change nothing.
    let before = attrs(&s, "A", 0);
    for bad in [
        json!({"glyph": "A", "shapes": [0], "height": 0.1}),
        json!({"glyph": "A", "shapes": [0], "width": 0}),
        json!({"glyph": "A", "shapes": [0], "width": -5}),
        json!({"glyph": "A", "shapes": [0], "width": 1e9}),
        json!({"glyph": "A", "shapes": [0], "position": 150}),
        json!({"glyph": "A", "shapes": [0], "join": "sharp"}),
        json!({"glyph": "A", "shapes": [0], "capStart": "pointy"}),
        json!({"glyph": "A", "shapes": [0]}),
        json!({"glyph": "A", "shapes": [0], "width": null, "join": "round"}),
        json!({"glyph": "A", "width": 10}),
        json!({"glyph": "A", "shapes": [3], "width": 10}),
    ] {
        assert!(s.execute("path.setStroke", &bad).is_err(), "{bad}");
    }
    assert_eq!(attrs(&s, "A", 0), before);

    run(&mut s, "path.setStroke", json!({"glyph": "A", "shapes": [0], "width": null}));
    assert!(attrs(&s, "A", 0).is_empty(), "every stroke attribute is gone");

    lock(&mut s, "A");
    assert!(s.execute("path.setStroke", &json!({"glyph": "A", "shapes": [0], "width": 10})).is_err());
}

#[test]
fn stroke_attributes_survive_saving() {
    let dir = temp_dir("stroke-save");
    let mut s = Session::with_document();
    add_line(&mut s, "A");
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": glyphcraft_testkit::rect(0.0, 0.0, 50.0, 50.0)}));
    run(
        &mut s,
        "path.setStroke",
        json!({"glyph": "A", "shapes": [0], "width": 30, "height": 20, "position": -100, "join": "bevel", "capEnd": "roundInset"}),
    );
    run(&mut s, "path.setMask", json!({"glyph": "A", "shapes": [1], "mask": true}));
    let want = (attrs(&s, "A", 0), attrs(&s, "A", 1));
    let file = dir.join("strokes.glyphs");
    save(s.font().unwrap(), &file, SaveFormat::Glyphs).unwrap();
    let (back, _) = open(&file, None).unwrap();
    let got = |i: usize| match &back.glyph("A").unwrap().layer("m01").unwrap().shapes[i] {
        Shape::Path(p) => p.info.attrs.clone(),
        other => panic!("not a path: {other:?}"),
    };
    assert_eq!((got(0), got(1)), want);

    // The forced cap axis has no key in that format; the native file keeps it.
    run(&mut s, "path.setStroke", json!({"glyph": "A", "shapes": [0], "capEnd": "axisAligned", "capAxis": "x"}));
    let native = dir.join("strokes.glyphcraft");
    save(s.font().unwrap(), &native, SaveFormat::Native).unwrap();
    let (back, _) = open(&native, None).unwrap();
    let Shape::Path(p) = &back.glyph("A").unwrap().layer("m01").unwrap().shapes[0] else { panic!("not a path") };
    assert_eq!(p.info.attrs, attrs(&s, "A", 0));
}

/// Scale Strokes of a component: one undo step, kept by a save, and its strokes stay as thick when it is decomposed.
#[test]
fn a_component_keeps_its_share_of_the_scale_for_strokes() {
    let mut s = Session::with_document();
    add_line(&mut s, "A");
    run(&mut s, "path.setStroke", json!({"glyph": "A", "shapes": [0], "width": 30}));
    run(&mut s, "glyph.addComponent", json!({"glyph": "B", "component": "A"}));
    run(&mut s, "component.setTransform", json!({"glyph": "B", "scaleX": 200, "scaleY": 200}));
    let share = |s: &mut Session| run(s, "component.describe", json!({"glyph": "B"}))["component"]["scaleStrokes"].as_f64();
    assert_eq!(share(&mut s), Some(0.0));
    let out = run(&mut s, "component.setTransform", json!({"glyph": "B", "scaleStrokes": 50}));
    assert_eq!(out["scaleStrokes"], json!(50.0));
    s.execute("component.setTransform", &json!({"glyph": "B", "scaleStrokes": 101})).unwrap_err();
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(share(&mut s), Some(0.0));
    run(&mut s, "edit.redo", json!({}));

    let dir = temp_dir("scale-strokes");
    for (name, format) in [("a.glyphcraft", SaveFormat::Native), ("a.glyphs", SaveFormat::Glyphs), ("a.ufo", SaveFormat::Ufo)] {
        save(s.font().unwrap(), &dir.join(name), format).unwrap();
        let (back, _) = open(&dir.join(name), None).unwrap();
        let id = back.masters[0].id.clone();
        let Shape::Component(c) = &back.glyph("B").unwrap().layer(&id).unwrap().shapes[0] else { panic!("no component in {name}") };
        assert_eq!(c.scale_strokes(), 50.0, "{name}");
    }

    let before = area(&outline(&s, "B"));
    assert!(near(before, 200.0 * 45.0), "{before}");
    run(&mut s, "component.decompose", json!({"glyph": "B"}));
    assert!(near(area(&outline(&s, "B")), before));
}

#[test]
fn expand_outline_replaces_a_stroke_by_its_outline() {
    let mut s = Session::with_document();
    add_line(&mut s, "A");
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": glyphcraft_testkit::rect(200.0, 0.0, 300.0, 100.0)}));
    run(&mut s, "path.setStroke", json!({"glyph": "A", "shapes": [0], "width": 20}));
    assert!(near(area(&outline(&s, "A")), 2000.0 + 10_000.0), "the composite draws the stroke");

    let r = run(&mut s, "path.expandOutline", json!({"glyph": "A"}));
    assert_eq!(r["paths"], 1);
    assert_eq!(r["selection"]["shapes"], json!([0]));
    let l = layer(&s, "A", "m01");
    assert_eq!(l.shapes.len(), 2);
    let Shape::Path(p) = &l.shapes[0] else { panic!("not a path") };
    assert!(p.closed && p.info.attrs.is_empty());
    let mut points: Vec<(f64, f64)> = p.nodes.iter().map(|n| (n.x, n.y)).collect();
    points.sort_by(|a, b| a.partial_cmp(b).unwrap());
    assert_eq!(points, [(0.0, -10.0), (0.0, 10.0), (100.0, -10.0), (100.0, 10.0)]);
    assert!(near(p.to_bez().unwrap().area(), 2000.0), "counter-clockwise");
    assert!(matches!(&l.shapes[1], Shape::Path(q) if q.nodes.len() == 4), "the unstroked path stays");
    let kept = l.parts(glyphcraft_engine::model::LayerSide::Background).shapes;
    assert!(matches!(kept, [Shape::Path(q)] if !q.closed && q.info.attrs.stroke_width.is_some()), "the middle line is kept: {kept:?}");

    assert!(s.execute("path.expandOutline", &json!({"glyph": "A"})).is_err(), "nothing is stroked any more");
    run(&mut s, "edit.undo", json!({}));
    assert!(attrs(&s, "A", 0).stroke_width.is_some());

    // A stroked closed path becomes a ring: two paths, one each way.
    run(&mut s, "path.setStroke", json!({"glyph": "A", "shapes": [1], "width": 20}));
    assert!(s.execute("path.expandOutline", &json!({"glyph": "A", "shapes": [5]})).is_err());
    let r = run(&mut s, "path.expandOutline", json!({"glyph": "A", "shapes": [1]}));
    assert_eq!(r["selection"]["shapes"], json!([1, 2]));
    let l = layer(&s, "A", "m01");
    assert_eq!(l.shapes.len(), 3);
    let ring: f64 = l.shapes[1..].iter().map(|sh| if let Shape::Path(p) = sh { p.to_bez().unwrap().area() } else { 0.0 }).sum();
    assert!(near(ring, 120.0 * 120.0 - 80.0 * 80.0), "{ring}");
    assert!(attrs(&s, "A", 0).stroke_width.is_some(), "only the listed path is expanded");

    // A locked glyph refuses it; in the Font View form it is skipped, like a glyph without a
    // stroked path.
    add_line(&mut s, "C");
    run(&mut s, "path.setStroke", json!({"glyph": "C", "shapes": [0], "width": 5}));
    lock(&mut s, "A");
    assert!(s.execute("path.expandOutline", &json!({"glyph": "A"})).is_err());
    let r = run(&mut s, "path.expandOutline", json!({"glyphs": ["A", "B", "C"]}));
    assert_eq!(r["glyphs"], json!(["C"]));
    let skipped: Vec<&str> = r["skipped"].as_array().unwrap().iter().map(|v| v["glyph"].as_str().unwrap()).collect();
    assert_eq!(skipped, ["A", "B"]);
}

/// A quadratic layer keeps its curve type: the expanded outline, round caps included, is made
/// of quadratic splines, within half a unit of the stroke the composite draws.
#[test]
fn expand_outline_keeps_a_quadratic_layer_quadratic() {
    let mut s = Session::with_document();
    let arc = json!([{"x": 0, "y": 0}, {"x": 100, "y": 150, "type": "offcurve"}, {"x": 200, "y": 0, "type": "qcurve"}]);
    run(&mut s, "path.addPath", json!({"glyph": "A", "closed": false, "nodes": arc}));
    run(&mut s, "path.setStroke", json!({"glyph": "A", "shapes": [0], "width": 20, "capStart": "round", "capEnd": "round"}));
    let drawn = outline(&s, "A");
    let perimeter: f64 = drawn.iter().map(|p| p.perimeter(0.1)).sum();
    run(&mut s, "path.expandOutline", json!({"glyph": "A"}));
    let l = layer(&s, "A", "m01");
    let paths: Vec<&Path> = l.shapes.iter().filter_map(|sh| if let Shape::Path(p) = sh { Some(p) } else { None }).collect();
    assert!(!paths.is_empty());
    let kinds: Vec<NodeKind> = paths.iter().flat_map(|p| p.nodes.iter().map(|n| n.kind)).collect();
    assert!(!kinds.contains(&NodeKind::Curve), "{kinds:?}");
    assert!(kinds.contains(&NodeKind::QCurve), "{kinds:?}");
    let expanded: f64 = paths.iter().map(|p| p.to_bez().unwrap().area()).sum();
    assert!((expanded - area(&drawn)).abs() <= 0.5 * perimeter, "{expanded} against {}", area(&drawn));
}

/// Glyph `I`: a stroked square (path 0), a component and a stem (path 1, shape 2). A stem hint
/// and a corner component sit on the stem, another stem hint and a corner component on the stroked square.
fn hinted() -> Session {
    let mut s = Session::with_document();
    run(&mut s, "glyph.newGlyph", json!({"name": "_corner.one"}));
    s.edit("setup", |font| {
        let mut g = font.glyph_mut("I")?;
        let layer = g.layer_mut("m01").unwrap();
        let mut square = Path::rect(0.0, 0.0, 100.0, 100.0);
        square.info.attrs.stroke_width = Some(Dimension::Number(20.0));
        layer.shapes = vec![Shape::Path(square), Shape::Component(Component::new("B", 0.0, 0.0)), Shape::Path(Path::rect(400.0, 0.0, 500.0, 700.0))];
        let node = |path, node| Edge::Node(NodeRef::new(path, node));
        set_ps_hints(layer, &[PsHint::stem(true, node(1, 0), node(1, 3)), PsHint::stem(false, node(0, 0), node(0, 1))]).unwrap();
        layer.info.hints.push(CornerHint::new("_corner.one", 2, 1).to_hint());
        layer.info.hints.push(CornerHint::new("_corner.one", 0, 2).to_hint());
        Ok(())
    })
    .unwrap();
    s
}

#[test]
fn expand_outline_keeps_hints_on_their_nodes() {
    let mut s = hinted();
    let r = run(&mut s, "path.expandOutline", json!({"glyph": "I"}));
    assert_eq!(r["selection"]["shapes"], json!([0, 1]), "the ring is two paths");
    let l = layer(&s, "I", "m01");
    assert_eq!(l.shapes.len(), 4);
    let ps: Vec<PsHint> = ps_hints(&l).unwrap().into_iter().map(|(_, h)| h).collect();
    let node = |path, node| Edge::Node(NodeRef::new(path, node));
    assert_eq!((ps[0].origin, ps[0].other), (node(2, 0), Some(node(2, 3))), "the stem is the third path now");
    assert_eq!(ps[0].edges(&l).unwrap(), (0.0, 700.0));
    assert_eq!((ps[1].origin, ps[1].other), (Edge::Value(0.0), Some(Edge::Value(100.0))), "the expanded square's ends are unlinked at their places");
    assert_eq!(r["hintUpkeep"]["unlinked"], json!(2), "{r}");
    let corners: Vec<CornerTarget> = l.info.hints.iter().filter_map(|h| corner::corner_hint(h).unwrap()).map(|c| c.target).collect();
    assert_eq!(corners, [CornerTarget::Node { shape: 3, node: 1 }], "a corner counts shapes, the component included");
    let removed = r["hintUpkeep"]["removed"].as_array().unwrap();
    assert_eq!(removed.len(), 1, "the corner on the expanded square is removed: {r}");
    assert!(removed[0].as_str().unwrap().contains("corner component"), "{r}");

    // Undo puts the hints back with the stroke.
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(ps_hints(&layer(&s, "I", "m01")).unwrap().len(), 2);
}

/// `A` with a stroked open line in both masters; a second master `m02`.
fn two_masters() -> Session {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        let mut m = font.default_master()?.clone();
        m.id = "m02".into();
        m.name = "Bold".into();
        Arc::make_mut(&mut font.masters).push(m);
        let mut g = font.glyph_mut("A")?;
        let mut line = Path::new(false, vec![Node::new(0.0, 0.0, NodeKind::Line), Node::new(100.0, 0.0, NodeKind::Line)]);
        line.info.attrs.stroke_width = Some(Dimension::Number(20.0));
        g.layers.first_mut().unwrap().shapes.push(Shape::Path(line.clone()));
        let mut l = Layer::new("m02", 600.0);
        line.info.attrs.stroke_width = Some(Dimension::Number(40.0));
        l.shapes.push(Shape::Path(line));
        g.layers.push(l);
        Ok(())
    })
    .unwrap();
    s
}

#[test]
fn expand_outline_for_all_masters() {
    let mut s = two_masters();
    let r = run(&mut s, "path.expandOutlineForAllMasters", json!({"glyph": "A", "shapes": [0]}));
    assert_eq!((r["glyphs"].clone(), r["skipped"].clone()), (json!(["A"]), json!([])));
    for (id, thick) in [("m01", 20.0), ("m02", 40.0)] {
        let l = layer(&s, "A", id);
        let Shape::Path(p) = &l.shapes[0] else { panic!("not a path") };
        assert!(p.closed && p.info.attrs.is_empty());
        assert!(near(p.to_bez().unwrap().area(), 100.0 * thick), "{id}");
    }
    assert!(s.execute("path.expandOutlineForAllMasters", &json!({"glyph": "A"})).is_err(), "no stroke is left");
    assert!(s.execute("path.expandOutlineForAllMasters", &json!({"glyph": "A", "layer": "m01"})).is_err());
    run(&mut s, "edit.undo", json!({}));
    let r = run(&mut s, "path.expandOutlineForAllMasters", json!({"glyphs": ["A", "B"]}));
    assert_eq!(r["glyphs"], json!(["A"]));
    assert!(r["skipped"].as_array().unwrap().iter().all(|v| v["glyph"] == "B"));
}

/// `A`: a component of `B` (a 100-unit square), then a square over its right half, then a
/// square above both. `B` is filled by `path.addPath`.
fn masked() -> Session {
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "B", "nodes": glyphcraft_testkit::rect(0.0, 0.0, 100.0, 100.0)}));
    s.edit("setup", |font| {
        let mut g = font.glyph_mut("A")?;
        let l = g.layer_mut("m01").unwrap();
        l.shapes.push(Shape::Component(Component::new("B", 0.0, 0.0)));
        l.shapes.push(Shape::Path(Path::rect(50.0, 0.0, 150.0, 100.0)));
        l.shapes.push(Shape::Path(Path::rect(0.0, 200.0, 100.0, 300.0)));
        Ok(())
    })
    .unwrap();
    s
}

#[test]
fn a_mask_cuts_the_shapes_below_it_components_included() {
    let mut s = masked();
    run(&mut s, "path.setMask", json!({"glyph": "A", "shapes": [1], "mask": true}));
    assert_eq!(attrs(&s, "A", 1).mask, Some(1));
    let out = outline(&s, "A");
    assert!(near(area(&out), 5000.0 + 10_000.0), "{}", area(&out));
    assert!(covers(&out, 25.0, 50.0), "the component's left half stays");
    assert!(!covers(&out, 75.0, 50.0) && !covers(&out, 125.0, 50.0), "the mask cuts and is not drawn");
    assert!(covers(&out, 50.0, 250.0), "the square above the mask is whole");

    // A stroked mask cuts with its stroke: a line across the component's middle, 20 wide.
    run(&mut s, "path.setMask", json!({"glyph": "A", "shapes": [1], "mask": false}));
    add_line(&mut s, "A");
    run(&mut s, "path.setStroke", json!({"glyph": "A", "shapes": [3], "width": 20}));
    run(&mut s, "path.setMask", json!({"glyph": "A", "shapes": [3], "mask": true}));
    let out = outline(&s, "A");
    assert!(!covers(&out, 25.0, 5.0) && !covers(&out, 75.0, 5.0) && covers(&out, 25.0, 50.0));
    assert!(covers(&out, 125.0, 5.0), "the band ends where the line ends");

    assert!(s.execute("path.setMask", &json!({"glyph": "A", "shapes": [0], "mask": true})).is_err(), "a component is not a path");
    assert!(s.execute("path.setMask", &json!({"glyph": "A", "shapes": [1]})).is_err(), "`mask` or `mode` is required");
    lock(&mut s, "A");
    assert!(s.execute("path.setMask", &json!({"glyph": "A", "shapes": [1], "mask": true})).is_err());
}

#[test]
fn an_intersecting_mask_keeps_the_overlap_in_every_format_version() {
    for version in [None, Some(4)] {
        let mut s = Session::with_document();
        s.edit("version", |font| {
            font.source.glyphs_version = version;
            Ok(())
        })
        .unwrap();
        // A square, then a circle of radius 50 centred on the square's right edge.
        run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": glyphcraft_testkit::rect(0.0, 0.0, 100.0, 100.0)}));
        run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": glyphcraft_testkit::oval(100.0, 50.0, 50.0, 50.0)}));
        let r = run(&mut s, "path.setMask", json!({"glyph": "A", "shapes": [1], "mode": "intersect"}));
        assert_eq!((&r["mask"], &r["mode"]), (&json!(true), &json!("intersect")));
        assert_eq!(attrs(&s, "A", 1).mask, Some(2));
        let out = outline(&s, "A");
        let half_disc = std::f64::consts::PI * 2500.0 / 2.0;
        assert!((area(&out) - half_disc).abs() < 40.0, "version {version:?}: {}", area(&out));
        assert!(covers(&out, 90.0, 50.0), "the overlap stays");
        assert!(!covers(&out, 10.0, 50.0) && !covers(&out, 130.0, 50.0), "the square outside the circle and the circle outside the square go");

        // Subtract gives the square minus the half disc; clearing the mask removes the mode.
        let r = run(&mut s, "path.setMask", json!({"glyph": "A", "shapes": [1], "mask": true, "mode": "subtract"}));
        assert_eq!(r["mode"], json!("subtract"));
        assert!((area(&outline(&s, "A")) - (10_000.0 - half_disc)).abs() < 40.0);
        run(&mut s, "path.setMask", json!({"glyph": "A", "shapes": [1], "mode": "intersect"}));
        let r = run(&mut s, "path.setMask", json!({"glyph": "A", "shapes": [1], "mask": false}));
        assert_eq!(r["mode"], Value::Null);
        assert!(attrs(&s, "A", 1).is_empty(), "{:?}", attrs(&s, "A", 1));
        assert!(s.execute("path.setMask", &json!({"glyph": "A", "shapes": [1], "mask": false, "mode": "intersect"})).is_err());
        assert!(s.execute("path.setMask", &json!({"glyph": "A", "shapes": [1], "mode": "xor"})).is_err());
    }
}

#[test]
fn an_intersecting_mask_survives_a_ufo() {
    let dir = temp_dir("mask-ufo");
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": glyphcraft_testkit::rect(0.0, 0.0, 100.0, 100.0)}));
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": glyphcraft_testkit::rect(50.0, 0.0, 150.0, 100.0)}));
    run(&mut s, "path.setMask", json!({"glyph": "A", "shapes": [1], "mode": "intersect"}));
    let file = dir.join("masks.ufo");
    save(s.font().unwrap(), &file, SaveFormat::Ufo).unwrap();
    let (back, _) = open(&file, None).unwrap();
    let l = back.glyph("A").unwrap().layers[0].clone();
    let out = layer_outline(&back, &l).unwrap();
    assert!(near(area(&out), 5000.0) && covers(&out, 75.0, 50.0) && !covers(&out, 25.0, 50.0), "{}", area(&out));
}

#[test]
fn shape_order_decides_what_a_mask_cuts() {
    let mut s = masked();
    run(&mut s, "path.setMask", json!({"glyph": "A", "shapes": [1], "mask": true}));
    // The mask first: nothing is below it, so it cuts nothing.
    let r = run(&mut s, "filter.shapeOrder", json!({"glyph": "A", "order": [1, 0, 2]}));
    assert_eq!(r["order"], json!([1, 0, 2]));
    let l = layer(&s, "A", "m01");
    assert!(matches!(&l.shapes[1], Shape::Component(c) if c.glyph == "B"));
    let out = outline(&s, "A");
    assert!(near(area(&out), 20_000.0) && covers(&out, 75.0, 50.0));

    for bad in [
        json!({"glyph": "A"}),
        json!({"glyph": "A", "order": [0, 0, 1]}),
        json!({"glyph": "A", "order": [0, 1]}),
        json!({"glyph": "A", "order": [0, 1, 5]}),
        json!({"glyph": "A", "order": [0, 1, -2]}),
    ] {
        assert!(s.execute("filter.shapeOrder", &bad).is_err(), "{bad}");
    }
    run(&mut s, "edit.undo", json!({}));
    assert!(near(area(&outline(&s, "A")), 15_000.0));
    lock(&mut s, "A");
    assert!(s.execute("filter.shapeOrder", &json!({"glyph": "A", "order": [2, 1, 0]})).is_err());
}

// A path flagged Reverse Paths is exported in the opposite direction; clearing the flag restores
// it, and the stored nodes never change.
#[test]
fn set_reverse_paths_reverses_the_exported_path_only() {
    let mut s = Session::with_document();
    add_line(&mut s, "A");
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": glyphcraft_testkit::rect(0.0, 0.0, 50.0, 50.0)}));
    let plain = area(&outline(&s, "A"));
    let nodes = |s: &Session| match &layer(s, "A", "m01").shapes[1] {
        Shape::Path(p) => p.nodes.iter().map(|n| (n.x, n.y)).collect::<Vec<_>>(),
        other => panic!("not a path: {other:?}"),
    };
    let stored = nodes(&s);
    let r = run(&mut s, "path.setReversePaths", json!({"glyph": "A", "shapes": [1]}));
    assert_eq!(r["reverse"], json!(true));
    assert!(attrs(&s, "A", 1).reverse_paths);
    assert!(near(area(&outline(&s, "A")), -plain), "flagged: {} vs {plain}", area(&outline(&s, "A")));
    assert_eq!(nodes(&s), stored);
    run(&mut s, "path.setReversePaths", json!({"glyph": "A", "shapes": [1], "reverse": false}));
    assert!(near(area(&outline(&s, "A")), plain));
}

#[test]
fn saving_names_the_path_data_a_format_drops() {
    let dir = temp_dir("path-losses");
    let mut s = Session::with_document();
    s.edit("version", |font| {
        font.source.glyphs_version = Some(4);
        Ok(())
    })
    .unwrap();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": glyphcraft_testkit::rect(0.0, 0.0, 100.0, 100.0)}));
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": glyphcraft_testkit::rect(50.0, 0.0, 150.0, 100.0)}));
    run(&mut s, "path.setStroke", json!({"glyph": "A", "shapes": [0], "width": 10, "capEnd": "axisAligned", "capAxis": "x"}));
    run(&mut s, "path.setMask", json!({"glyph": "A", "shapes": [1], "mode": "intersect"}));
    run(&mut s, "path.nameContour", json!({"glyph": "A", "path": 0, "name": "stem"}));
    let mut saved = |name: &str, version: u32| {
        run(&mut s, "file.saveAs", json!({"path": dir.join(name).to_str().unwrap(), "version": version}))["losses"].to_string()
    };
    // The generic count of another format's keys, which names nothing.
    let unnamed = "keys read from that format";

    for (name, version) in [("four.glyphs", 4), ("three.glyphs", 3)] {
        let lost = saved(name, version);
        assert!(!lost.contains("axis-aligned") && !lost.contains("contour names"), "{version}: {lost}");
        assert!(!lost.contains("intersecting masks") && !lost.contains(unnamed), "{version}: {lost}");
    }
    // Version 2 has no path attributes; the name is kept.
    let v2 = saved("two.glyphs", 2);
    assert!(v2.contains("the forced axes of axis-aligned caps (1)") && v2.contains("intersecting masks, left out"), "{v2}");
    assert!(!v2.contains("contour names") && !v2.contains(unnamed), "{v2}");
    let ufo = saved("paths.ufo", 3);
    assert!(!ufo.contains("contour names"), "a UFO keeps them: {ufo}");
    assert!(!ufo.contains("axis-aligned") && !ufo.contains("intersecting") && !ufo.contains(unnamed), "{ufo}");
}

/// `A` with a stroked open path in two masters, with round joins: it bends in `m01` and runs
/// straight in `m02`, so the united outline of one has an arc and that of the other has none.
fn bending_masters() -> Session {
    let mut s = two_masters();
    s.edit("bend", |font| {
        let mut g = font.glyph_mut("A")?;
        for (layer, rise) in g.layers.iter_mut().zip([80.0, 0.0]) {
            let Some(Shape::Path(p)) = layer.shapes.first_mut() else { panic!("not a path") };
            p.nodes.push(Node::new(200.0, rise, NodeKind::Line));
            p.info.attrs.line_join = Some(1);
        }
        Ok(())
    })
    .unwrap();
    s
}

/// The closedness and node types of a layer's paths.
fn points(l: &Layer) -> Vec<(bool, Vec<NodeKind>)> {
    l.shapes.iter().filter_map(|sh| if let Shape::Path(p) = sh { Some((p.closed, p.nodes.iter().map(|n| n.kind).collect())) } else { None }).collect()
}

fn covered(l: &Layer) -> Vec<BezPath> {
    let pieces: Vec<BezPath> = l
        .shapes
        .iter()
        .filter_map(|sh| if let Shape::Path(p) = sh { Some(p.to_bez().unwrap()) } else { None })
        .filter(|p| p.area().abs() > 1e-9)
        .collect();
    glyphcraft_pathops::union(&pieces).unwrap()
}

#[test]
fn expand_outline_for_all_masters_keeps_differing_masters_compatible() {
    let mut s = bending_masters();
    let drawn: Vec<f64> = ["m01", "m02"].iter().map(|id| area(&layer_outline(s.font().unwrap(), &layer(&s, "A", id)).unwrap())).collect();
    let r = run(&mut s, "path.expandOutlineForAllMasters", json!({"glyph": "A"}));
    assert_eq!(r["compatible"], json!([{"glyph": "A", "layer": "m01"}, {"glyph": "A", "layer": "m02"}]));
    let (a, b) = (layer(&s, "A", "m01"), layer(&s, "A", "m02"));
    assert!(a.shapes.len() > 1, "one path for each segment and corner");
    assert_eq!(points(&a), points(&b));
    for (l, want) in [(&a, drawn[0]), (&b, drawn[1])] {
        let got = area(&covered(l));
        assert!((got - want).abs() <= 0.01 * want, "{got} against {want}");
    }

    // Masters whose united outlines already agree stay united.
    let mut s = two_masters();
    let r = run(&mut s, "path.expandOutlineForAllMasters", json!({"glyph": "A"}));
    assert_eq!(r["compatible"], json!([]));
    assert_eq!(layer(&s, "A", "m01").shapes.len(), 1);
}

#[test]
fn expand_outline_keep_compatible_on_one_layer_matches_the_other_masters() {
    let mut s = bending_masters();
    run(&mut s, "path.expandOutline", json!({"glyph": "A", "keepCompatible": true}));
    let a = layer(&s, "A", "m01");
    // The first master has no stroke left to plan the second one with.
    assert!(s.execute("path.expandOutline", &json!({"glyph": "A", "layer": "m02", "keepCompatible": true})).is_err());
    run(&mut s, "edit.undo", json!({}));

    run(&mut s, "path.expandOutline", json!({"glyphs": ["A"], "layers": ["m01", "m02"], "keepCompatible": true}));
    assert_eq!(layer(&s, "A", "m01").shapes, a.shapes);
    assert_eq!(points(&a), points(&layer(&s, "A", "m02")));
}

#[test]
fn keep_compatible_refuses_masks_and_strokes_on_some_masters_only() {
    let mut s = bending_masters();
    s.edit("mask", |font| {
        let mut g = font.glyph_mut("A")?;
        for layer in &mut g.layers {
            let Some(Shape::Path(p)) = layer.shapes.first_mut() else { panic!("not a path") };
            p.info.attrs.mask = Some(1);
        }
        Ok(())
    })
    .unwrap();
    let before = layer(&s, "A", "m01").shapes;
    assert!(s.execute("path.expandOutline", &json!({"glyph": "A", "keepCompatible": true})).is_err());
    assert_eq!(layer(&s, "A", "m01").shapes, before);
    // Without it, and in the all-masters form, the united outlines are written as before.
    let r = run(&mut s, "path.expandOutlineForAllMasters", json!({"glyph": "A"}));
    assert_eq!(r["compatible"], json!([]));

    let mut s = bending_masters();
    s.edit("one master", |font| {
        let mut g = font.glyph_mut("A")?;
        let Some(Shape::Path(p)) = g.layers.last_mut().unwrap().shapes.first_mut() else { panic!("not a path") };
        p.info.attrs.stroke_width = None;
        Ok(())
    })
    .unwrap();
    assert!(s.execute("path.expandOutline", &json!({"glyph": "A", "keepCompatible": true})).is_err());
    let r = run(&mut s, "path.expandOutline", json!({"glyphs": ["A"], "keepCompatible": true}));
    assert_eq!((r["glyphs"].clone(), r["skipped"].as_array().unwrap().len()), (json!([]), 1));
}

/// `mask = 0` in a file is no mask.
#[test]
fn keep_compatible_takes_a_mask_value_of_0_as_no_mask() {
    let mut s = bending_masters();
    s.edit("no mask", |font| {
        let mut g = font.glyph_mut("A")?;
        for layer in &mut g.layers {
            let Some(Shape::Path(p)) = layer.shapes.first_mut() else { panic!("not a path") };
            p.info.attrs.mask = Some(0);
        }
        Ok(())
    })
    .unwrap();
    run(&mut s, "path.expandOutline", json!({"glyph": "A", "keepCompatible": true}));
    assert!(layer(&s, "A", "m01").shapes.len() > 1);
}

/// Value 2 of a mask intersects in version 4 of the file format and subtracts before it.
#[test]
fn changing_the_file_format_version_keeps_what_a_mask_does() {
    let mut s = Session::with_document();
    run(&mut s, "font.settings.set", json!({"fileFormatVersion": 4}));
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": glyphcraft_testkit::rect(0.0, 0.0, 100.0, 100.0)}));
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": glyphcraft_testkit::rect(30.0, 0.0, 150.0, 100.0)}));
    run(&mut s, "path.setMask", json!({"glyph": "A", "shapes": [1], "mode": "intersect"}));
    let drawn = |s: &Session| area(&layer_outline(s.font().unwrap(), &layer(s, "A", "m01")).unwrap());
    assert!(near(drawn(&s), 7_000.0), "{}", drawn(&s));
    for version in [3, 2, 4] {
        run(&mut s, "font.settings.set", json!({"fileFormatVersion": version}));
        assert!(near(drawn(&s), 7_000.0), "version {version}: {}", drawn(&s));
    }
}
