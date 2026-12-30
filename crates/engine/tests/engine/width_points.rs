//! Width points between the nodes of a stroke (20.2.3): the commands, the drawing, edits of the path, masters and files.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::cmd::stroke::layer_outline;
use glyphcraft_engine::io::{SaveFormat, open, save};
use glyphcraft_engine::model::{Dimension, Layer, Node, NodeKind, Path, Shape, node_width, width_points};
use glyphcraft_geom::Shape as _;
use glyphcraft_testkit::temp_dir;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn layer(s: &Session, id: &str) -> Layer {
    s.font().unwrap().glyph("A").unwrap().layer(id).unwrap().clone()
}

fn path(layer: &Layer) -> &Path {
    if let Some(Shape::Path(p)) = layer.shapes.first() { p } else { panic!("no path") }
}

/// Place, left and right of the width points on the segment that ends at `node`.
fn points(path: &Path, node: usize) -> Vec<(f64, f64, f64)> {
    width_points::get(&path.nodes[node]).iter().map(|p| (p.at, p.sides[0], p.sides[1])).collect()
}

fn area(s: &Session, id: &str) -> f64 {
    layer_outline(s.font().unwrap(), &layer(s, id)).unwrap().iter().map(|p| p.area()).sum()
}

/// `A` with an open line from (0, 0) to (100, 0), its stroke 20 wide in `m01` and 40 in `m02`.
fn session() -> Session {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        let mut m = font.default_master()?.clone();
        m.id = "m02".into();
        m.name = "Bold".into();
        Arc::make_mut(&mut font.masters).push(m);
        let mut g = font.glyph_mut("A")?;
        let mut line = Path::new(false, vec![Node::new(0.0, 0.0, NodeKind::Line), Node::new(100.0, 0.0, NodeKind::Line)]);
        line.info.attrs.stroke_width = Some(Dimension::Number(20.0));
        g.layers.first_mut().unwrap().shapes = vec![Shape::Path(line.clone())];
        line.info.attrs.stroke_width = Some(Dimension::Number(40.0));
        let mut l = Layer::new("m02", 600.0);
        l.shapes.push(Shape::Path(line));
        g.layers.push(l);
        Ok(())
    })
    .unwrap();
    s
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-3
}

#[test]
fn a_width_point_shapes_the_stroke_and_undo_takes_it_away() {
    let mut s = session();
    let r = run(&mut s, "path.addPenPoint", json!({"glyph": "A", "segment": [0, 1], "near": [50, 7], "left": 30, "right": 30}));
    assert_eq!((&r["widthPoint"], &r["t"], &r["widths"]), (&json!([0, 1, 0]), &json!(0.5), &json!([30.0, 30.0])));
    // Two trapezoids with parallel sides 20 and 60, each 50 long.
    assert!(close(area(&s, "m01"), 4000.0), "{}", area(&s, "m01"));

    let r = run(&mut s, "path.setPenPoint", json!({"glyph": "A", "widthPoint": [0, 1, 0], "t": 0.25, "right": 10}));
    assert_eq!((&r["t"], &r["widths"]), (&json!(0.25), &json!([30.0, 10.0])));
    let r = run(&mut s, "path.penPoints", json!({"glyph": "A"}));
    let listed = &r["widthPoints"][0];
    assert_eq!((&listed["x"], &listed["leftEdge"], &listed["rightEdge"]), (&json!(25.0), &json!([25.0, 30.0]), &json!([25.0, -10.0])));

    run(&mut s, "path.removePenPoints", json!({"glyph": "A", "widthPoints": [[0, 1, 0]]}));
    assert!(close(area(&s, "m01"), 2000.0));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(points(path(&layer(&s, "m01")), 1), [(0.25, 30.0, 10.0)]);
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "edit.undo", json!({}));
    assert!(points(path(&layer(&s, "m01")), 1).is_empty());

    for wrong in [json!({"left": -1}), json!({"t": 2}), json!({"segment": [0, 0]})] {
        let mut p = json!({"glyph": "A", "segment": [0, 1]});
        p.as_object_mut().unwrap().extend(wrong.as_object().unwrap().clone());
        assert!(s.execute("path.addPenPoint", &p).is_err(), "{p}");
    }
}

#[test]
fn an_edit_of_the_path_keeps_the_look_of_the_stroke() {
    let mut s = session();
    run(&mut s, "path.addPenPoint", json!({"glyph": "A", "segment": [0, 1], "t": 0.5, "left": 30, "right": 40}));
    let drawn = area(&s, "m01");
    // The stroke passes through a node before the point as it did, so the node gets no widths, and the point goes with its part.
    run(&mut s, "path.insertNode", json!({"glyph": "A", "segment": [0, 1], "t": 0.2}));
    let l = layer(&s, "m01");
    assert_eq!(node_width::get(&path(&l).nodes[1]), None);
    assert_eq!((points(path(&l), 1), points(path(&l), 2)), (vec![], vec![(0.375, 30.0, 40.0)]));
    // The smooth edge is drawn with curves that fit it closely, cut at the node: a hundredth of a unit over the length of 100.
    assert!((area(&s, "m01") - drawn).abs() < 1.0, "{} against {drawn}", area(&s, "m01"));
    // Without the node the point is where it was.
    run(&mut s, "edit.delete", json!({"glyph": "A", "points": [[0, 1]]}));
    assert_eq!(points(path(&layer(&s, "m01")), 1), [(0.5, 30.0, 40.0)]);
}

#[test]
fn masters_keep_as_many_width_points_and_expand_alike() {
    let mut s = session();
    let add = |t: f64, more: Value| {
        let mut p = json!({"glyph": "A", "segment": [0, 1], "t": t, "left": 30, "right": 30});
        p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        p
    };
    let counts = |s: &Session| (points(path(&layer(s, "m01")), 1).len(), points(path(&layer(s, "m02")), 1).len());
    run(&mut s, "path.addPenPoint", add(0.5, json!({"matchLayers": true})));
    assert_eq!(points(path(&layer(&s, "m02")), 1), [(0.5, 20.0, 20.0)], "as wide as the stroke is there");
    // A second one stays on the same side of the first on every master.
    run(&mut s, "path.setPenPoint", json!({"glyph": "A", "layer": "m02", "widthPoint": [0, 1, 0], "t": 0.2}));
    run(&mut s, "path.addPenPoint", add(0.25, json!({"matchLayers": true})));
    assert_eq!(points(path(&layer(&s, "m02")), 1), [(0.1, 20.0, 20.0), (0.2, 20.0, 20.0)]);
    let outlines = |s: &mut Session| {
        run(s, "path.expandOutlineForAllMasters", json!({"glyph": "A"}));
        let nodes = |id: &str| layer(s, id).shapes.iter().map(|x| if let Shape::Path(p) = x { p.nodes.len() } else { 0 }).collect::<Vec<_>>();
        let out = (nodes("m01"), nodes("m02"));
        run(s, "edit.undo", json!({}));
        out
    };
    let (thin, bold) = outlines(&mut s);
    assert_eq!(thin, bold);
    run(&mut s, "path.removePenPoints", json!({"glyph": "A", "widthPoints": [[0, 1, 0]], "matchLayers": true}));
    assert_eq!(counts(&s), (1, 1));

    // One master without any is as good; different numbers are refused.
    run(&mut s, "path.removePenPoints", json!({"glyph": "A", "layer": "m02", "widthPoints": [[0, 1, 0]]}));
    let (thin, bold) = outlines(&mut s);
    assert_eq!((counts(&s), thin), ((1, 0), bold));
    for t in [0.3, 0.6] {
        run(&mut s, "path.addPenPoint", add(t, json!({"layer": "m02"})));
    }
    let e = s.execute("path.addPenPoint", &add(0.1, json!({"matchLayers": true}))).unwrap_err().to_string();
    assert!(e.contains("width points"), "{e}");
    assert_eq!(counts(&s), (1, 2), "nothing changed");
}

/// A node between the points of one master and behind those of the other: both still have as many on each part.
#[test]
fn a_node_added_on_every_master_keeps_the_numbers_of_width_points_alike() {
    let mut s = session();
    for (layer, t, side) in [("m01", 0.3, 30), ("m01", 0.6, 30), ("m02", 0.3, 30), ("m02", 0.4, 20)] {
        run(&mut s, "path.addPenPoint", json!({"glyph": "A", "layer": layer, "segment": [0, 1], "t": t, "left": side, "right": side}));
    }
    let drawn = [area(&s, "m01"), area(&s, "m02")];
    run(&mut s, "path.insertNode", json!({"glyph": "A", "segment": [0, 1], "t": 0.5, "matchLayers": true}));
    let places = |s: &Session, id: &str, node: usize| points(path(&layer(s, id)), node).iter().map(|p| p.0).collect::<Vec<_>>();
    assert_eq!((places(&s, "m01", 1), places(&s, "m02", 1)), (vec![0.6, 0.8], vec![0.6, 0.8]));
    // One without any is as good.
    assert_eq!((places(&s, "m01", 2), places(&s, "m02", 2)), (vec![0.2], vec![]));
    for (id, was) in ["m01", "m02"].into_iter().zip(drawn) {
        assert!(close(area(&s, id), was), "{id}: {} against {was}", area(&s, id));
    }
    run(&mut s, "path.expandOutlineForAllMasters", json!({"glyph": "A"}));
    let nodes = |id: &str| layer(&s, id).shapes.iter().map(|x| if let Shape::Path(p) = x { p.nodes.len() } else { 0 }).collect::<Vec<_>>();
    assert_eq!(nodes("m01"), nodes("m02"));
}

/// Two parallel curved strokes 30 units apart, one with a width point as wide as that.
#[test]
fn a_stroke_gets_no_width_points_of_the_one_beside_it() {
    let mut s = session();
    let curve = |y: f64| {
        let node = |x: f64, dy: f64, kind| Node::new(x, y + dy, kind);
        let nodes = vec![
            node(0.0, 0.0, NodeKind::Line),
            node(50.0, 100.0, NodeKind::OffCurve),
            node(150.0, 100.0, NodeKind::OffCurve),
            node(200.0, 0.0, NodeKind::Curve),
        ];
        let mut path = Path::new(false, nodes);
        path.info.attrs.stroke_width = Some(Dimension::Number(20.0));
        Shape::Path(path)
    };
    s.edit("curves", |font| {
        font.glyph_mut("A")?.layers.first_mut().unwrap().shapes = vec![curve(0.0), curve(30.0)];
        Ok(())
    })
    .unwrap();
    run(&mut s, "path.addPenPoint", json!({"glyph": "A", "segment": [1, 3], "t": 0.3, "left": 20, "right": 20}));
    run(&mut s, "path.addExtremes", json!({"glyph": "A"}));
    let l = layer(&s, "m01");
    let paths: Vec<&Path> = l.shapes.iter().map(|x| if let Shape::Path(p) = x { p } else { panic!("no path") }).collect();
    assert_eq!(paths.iter().map(|p| p.nodes.len()).collect::<Vec<_>>(), [7, 7]);
    assert!(!node_width::has_any(paths[0]), "{:?}", paths[0]);
    assert_eq!(points(paths[1], 3).len(), 1);
}

#[test]
fn every_source_format_keeps_width_points() {
    let dir = temp_dir("width-points-save");
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "closed": false, "nodes": [{"x": 0, "y": 0}, {"x": 100, "y": 0}]}));
    run(&mut s, "path.setStroke", json!({"glyph": "A", "shapes": [0], "width": 20}));
    run(&mut s, "path.addPenPoint", json!({"glyph": "A", "segment": [0, 1], "t": 0.7, "left": 12.5, "right": 0}));
    run(&mut s, "path.addPenPoint", json!({"glyph": "A", "segment": [0, 1], "t": 0.125, "left": 3, "right": 40}));
    for (name, format) in [("a.glyphcraft", SaveFormat::Native), ("a.glyphs", SaveFormat::Glyphs), ("a.ufo", SaveFormat::Ufo)] {
        let file = dir.join(name);
        save(s.font().unwrap(), &file, format).unwrap();
        let (back, _) = open(&file, None).unwrap();
        let glyph = back.glyph("A").unwrap();
        assert_eq!(points(path(&glyph.layers[0]), 1), [(0.125, 3.0, 40.0), (0.7, 12.5, 0.0)], "{name}");
    }
}

#[test]
fn an_angled_point_with_a_sharp_rate_reaches_the_outline_and_both_files() {
    let dir = temp_dir("width-points-pen");
    let mut s = session();
    let outline = |s: &Session| layer_outline(s.font().unwrap(), &layer(s, "m01")).unwrap();
    run(&mut s, "path.addPenPoint", json!({"glyph": "A", "segment": [0, 1], "t": 0.5, "left": 30, "right": 30}));
    let straight = outline(&s);
    run(&mut s, "path.setPenPoint", json!({"glyph": "A", "widthPoint": [0, 1, 0], "angle": 30, "rateBefore": -0.5}));
    // The sides lie along the turned line: the left edge is at (35, 26) and no longer at (50, 30).
    let turned = outline(&s);
    let box_of = |paths: &[glyphcraft_geom::BezPath]| paths.iter().map(|p| p.bounding_box()).reduce(|a, b| a.union(b)).unwrap();
    assert!((box_of(&turned).max_y() - 30.0 * 30f64.to_radians().cos()).abs() < 1.0, "{:?}", box_of(&turned));
    assert!((box_of(&straight).max_y() - 30.0).abs() < 0.5);

    for (name, format) in [("a.glyphcraft", SaveFormat::Native), ("a.glyphs", SaveFormat::Glyphs)] {
        let file = dir.join(name);
        save(s.font().unwrap(), &file, format).unwrap();
        let (back, _) = open(&file, None).unwrap();
        let glyph = back.glyph("A").unwrap();
        let pen = width_points::get(&path(&glyph.layers[0]).nodes[1])[0].pen;
        assert_eq!((pen.angle, pen.rates), (30.0, [-0.5, 1.0]), "{name}");
    }
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(outline(&s), straight);
}

#[test]
fn one_point_on_a_closed_path_has_no_step_at_the_start() {
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": [{"x": 0, "y": 0}, {"x": 400, "y": 0}, {"x": 400, "y": 400}, {"x": 0, "y": 400}]}));
    run(&mut s, "path.setStroke", json!({"glyph": "A", "shapes": [0], "width": 20}));
    run(&mut s, "path.addPenPoint", json!({"glyph": "A", "segment": [0, 2], "t": 0.5, "left": 40, "right": 40}));
    let layer = s.font().unwrap().glyph("A").unwrap().layers[0].clone();
    let runs = width_points::runs(path(&layer));
    assert!(!runs.is_empty());
    for (before, after) in runs.iter().zip(runs.iter().cycle().skip(1)) {
        let (end, start) = (before.sides_at(1.0), after.sides_at(0.0));
        assert!(close(end[0], start[0]) && close(end[1], start[1]), "{end:?} against {start:?}");
    }
}

#[test]
fn super_smooth_between_a_line_and_a_curve_keeps_the_nodes_of_every_master() {
    let mut s = Session::with_document();
    let nodes = json!([{"x": 0, "y": 0}, {"x": 0, "y": 200, "smooth": true}, {"x": 0, "y": 280, "type": "offcurve"},
        {"x": 120, "y": 400, "type": "offcurve"}, {"x": 200, "y": 400, "type": "curve"}]);
    run(&mut s, "path.addPath", json!({"glyph": "A", "closed": false, "nodes": nodes}));
    run(&mut s, "path.toggleNodeType", json!({"glyph": "A", "points": [[0, 1]], "to": "smooth", "superSmooth": true}));
    let layer = s.font().unwrap().glyph("A").unwrap().layers[0].clone();
    let drawn = path(&layer);
    let outline = drawn.resolved();
    // The curve begins one handle length (80) before the drawn node, with the nodes as many as before.
    assert_eq!((drawn.nodes[1].x, drawn.nodes[1].y), (0.0, 200.0));
    assert_eq!((outline.nodes[1].x, outline.nodes[1].y), (0.0, 120.0));
    assert_eq!(outline.nodes.len(), drawn.nodes.len());
    run(&mut s, "edit.undo", json!({}));
    assert!(!path(&s.font().unwrap().glyph("A").unwrap().layers[0]).nodes[1].is_super_smooth());

    // A line shorter than the handle takes nothing.
    run(&mut s, "selection.setPosition", json!({"glyph": "A", "points": [[0, 0]], "x": 0, "y": 150}));
    assert!(s.execute("path.toggleSuperSmooth", &json!({"glyph": "A", "points": [[0, 1]], "on": true})).is_err());
}
