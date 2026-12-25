//! Super-smooth nodes in the commands: `path.toggleSuperSmooth`, and what becomes of the mark when other commands
//! drag, split, combine, copy or interpolate a path that has one (`glyphcraft_model::super_smooth`).
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::corner::{CornerHint, CornerTarget, corner_hint};
use glyphcraft_engine::model::{Axis, Font, Glyph, GlyphTable, Layer, Master, Node, NodeKind, Path, PerAxis, Shape};
use glyphcraft_geom::{ParamCurve as _, ParamCurveNearest as _, Point};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// A bowl closed by a line: two curves meet at the node 3, off balance, and the nodes 0 and 6 are beside the line. `bend` moves
/// the last handle of the second curve.
fn bowl(dx: f64, bend: f64) -> Path {
    let points = [(-300.0, 300.0), (-300.0, 120.0), (-100.0, 0.0), (0.0, 0.0), (250.0, 0.0), (400.0, 150.0 + bend), (400.0, 400.0)];
    let mut nodes: Vec<Node> =
        points.iter().enumerate().map(|(i, &(x, y))| Node::new(x + dx, y, if i % 3 == 0 { NodeKind::Curve } else { NodeKind::OffCurve })).collect();
    nodes[0].kind = NodeKind::Line;
    nodes[3].smooth = true;
    Path::new(true, nodes)
}

/// [`bowl`] with the node 3 marked.
fn marked(dx: f64, bend: f64) -> Path {
    let mut path = bowl(dx, bend);
    path.nodes[3].set_super_smooth(true);
    path
}

/// The glyph `e` on the masters `thin` (100) and `black` (900).
fn session(thin: Vec<Path>, black: Vec<Path>) -> Session {
    let mut f = Font::new("Smooth");
    f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
    let master = |id: &str, at: f64| Master { id: id.into(), name: id.into(), location: PerAxis::as_read(vec![at]), ..Master::default() };
    f.masters = Arc::new(vec![master("thin", 100.0), master("black", 900.0)]);
    let layer = |id: &str, paths: Vec<Path>| {
        let mut l = Layer::new(id, 900.0);
        l.shapes = paths.into_iter().map(Shape::Path).collect();
        l
    };
    let mut e = Glyph::new("e");
    e.layers = vec![layer("thin", thin), layer("black", black)];
    f.glyphs = GlyphTable::from_glyphs(vec![Arc::new(e)]);
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    s
}

fn one(path: Path) -> Session {
    session(vec![path], vec![bowl(0.0, 40.0)])
}

fn layer<'a>(s: &'a Session, id: &str) -> &'a Layer {
    s.font().unwrap().glyph("e").unwrap().layers.iter().find(|l| l.id == id).unwrap()
}

fn paths(s: &Session, id: &str) -> Vec<Path> {
    layer(s, id).shapes.iter().filter_map(|shape| if let Shape::Path(p) = shape { Some(p.clone()) } else { None }).collect()
}

fn marks(path: &Path) -> Vec<usize> {
    path.nodes.iter().enumerate().filter(|(_, n)| n.is_super_smooth()).map(|(i, _)| i).collect()
}

/// The furthest that points along the outline of `a` lie from that of `b`.
fn apart(a: &Path, b: &Path) -> f64 {
    let b: Vec<_> = b.to_bez().unwrap().segments().collect();
    let a = a.to_bez().unwrap();
    let on_a = a.segments().flat_map(|seg| (0..=10).map(move |k| seg.eval(f64::from(k) / 10.0)));
    let far = |p: Point| b.iter().map(|seg| seg.nearest(p, 1e-6).distance_sq).fold(f64::INFINITY, f64::min).sqrt();
    on_a.collect::<Vec<Point>>().into_iter().map(far).fold(0.0, f64::max)
}

#[test]
fn the_mark_goes_on_and_off_and_only_between_two_curves() {
    let mut s = one(bowl(0.0, 0.0));
    let start = s.documents()[0].font.clone();
    let toggle = |s: &mut Session, more: Value| {
        let mut p = json!({"glyph": "e", "layer": "thin"});
        p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        s.execute("path.toggleSuperSmooth", &p)
    };
    // Beside the line, and a handle: refused, and no undo step.
    assert!(toggle(&mut s, json!({"points": [[0, 6]]})).is_err());
    assert!(toggle(&mut s, json!({"points": [[0, 0], [0, 6]], "on": true})).is_err());
    assert!(toggle(&mut s, json!({"points": [[0, 2]]})).is_err());
    assert!(Arc::ptr_eq(&start, &s.documents()[0].font));

    let out = toggle(&mut s, json!({"points": [[0, 3], [0, 6]]})).unwrap();
    assert_eq!((out["refused"][0]["point"].clone(), out["refused"].as_array().unwrap().len()), (json!([0, 6]), 1), "{out}");
    assert!(out["ordinary"].is_null(), "{out}");
    let on = paths(&s, "thin").remove(0);
    assert_eq!(on, marked(0.0, 0.0), "no point moves");
    assert!(apart(&on, &bowl(0.0, 0.0)) > 1.0, "the outline does");
    assert_eq!(marks(&paths(&s, "black")[0]), Vec::<usize>::new(), "without matchLayers only this layer");

    let twice = s.documents()[0].font.clone();
    toggle(&mut s, json!({"points": [[0, 3]], "on": true})).unwrap();
    assert!(Arc::ptr_eq(&twice, &s.documents()[0].font), "on again is no step");
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(paths(&s, "thin"), [bowl(0.0, 0.0)]);
    run(&mut s, "edit.redo", json!({}));
    assert_eq!(paths(&s, "thin"), [marked(0.0, 0.0)]);

    toggle(&mut s, json!({"points": [[0, 3]], "matchLayers": true, "on": false})).unwrap();
    assert_eq!(paths(&s, "thin"), [bowl(0.0, 0.0)]);
    toggle(&mut s, json!({"points": [[0, 3]], "matchLayers": true})).unwrap();
    assert_eq!((marks(&paths(&s, "thin")[0]), marks(&paths(&s, "black")[0])), (vec![3], vec![3]), "every matching master");
    run(&mut s, "edit.undo", json!({}));
    assert!(marks(&paths(&s, "black")[0]).is_empty(), "in one step");
}

#[test]
fn a_node_without_a_place_is_listed_as_ordinary() {
    let mut flat = bowl(0.0, 0.0);
    // The first curve is a straight line at the node.
    (flat.nodes[0].y, flat.nodes[1].y) = (0.0, 0.0);
    let mut s = one(flat);
    let out = run(&mut s, "path.toggleSuperSmooth", json!({"glyph": "e", "layer": "thin", "points": [[0, 3]]}));
    assert_eq!(out["ordinary"][0]["point"], json!([0, 3]), "{out}");
    assert!(out["ordinary"][0]["why"].as_str().is_some_and(|why| !why.is_empty()));
    let path = paths(&s, "thin").remove(0);
    assert_eq!(marks(&path), [3]);
    assert_eq!(path.to_bez().unwrap(), path.to_drawn_bez().unwrap());
}

#[test]
fn dragging_a_handle_moves_the_outline_and_not_the_drawn_node() {
    let mut s = one(marked(0.0, 0.0));
    let before = paths(&s, "thin")[0].effective_place(3).unwrap();
    run(&mut s, "selection.move", json!({"glyph": "e", "layer": "thin", "points": [[0, 4]], "dx": -100, "dy": 0}));
    let path = paths(&s, "thin").remove(0);
    assert_eq!((path.nodes[3].x, path.nodes[3].y, path.nodes[4].x), (0.0, 0.0, 150.0));
    assert!(path.effective_place(3).unwrap().distance(before) > 1.0);
}

/// Edits that split or cut a curve beside the marked node keep the outline, but for the rounding of new handles, and the mark.
/// Those elsewhere on the path leave the node where it was drawn.
#[test]
fn an_edit_that_keeps_the_look_keeps_it_beside_a_marked_node() {
    // The command, its parameters, the marked node after it, and whether the node stays where it was drawn.
    let table = [
        ("path.insertNode", json!({"segment": [0, 6], "t": 0.4}), 3, false),
        ("path.insertNode", json!({"segment": [0, 3], "t": 0.4}), 6, false),
        ("path.insertNode", json!({"segment": [0, 0], "t": 0.5}), 3, true),
        ("path.insertNodeAt", json!({"segment": [0, 6], "x": 200}), 3, false),
        ("path.convertSegmentToCurve", json!({"segments": [[0, 0]]}), 3, true),
        ("path.addExtremes", json!({}), 3, true),
        ("path.tidyUpPaths", json!({}), 3, true),
    ];
    for (id, more, node, drawn) in table {
        let mut s = one(marked(0.0, 0.0));
        let mut p = json!({"glyph": "e", "layer": "thin"});
        p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        run(&mut s, id, p);
        let now = paths(&s, "thin").remove(0);
        assert_eq!(marks(&now), [node], "{id} {more}");
        assert!(apart(&now, &marked(0.0, 0.0)) < 1.5, "{id} {more}: {}", apart(&now, &marked(0.0, 0.0)));
        assert_eq!((now.nodes[node].x, now.nodes[node].y) == (0.0, 0.0), drawn, "{id} {more}: {:?}", now.nodes[node]);
    }
}

#[test]
fn a_node_that_becomes_a_corner_an_end_or_gets_a_curve_is_ordinary() {
    // A mark that waits: the node 6 is beside the line.
    let mut waiting = marked(0.0, 0.0);
    waiting.nodes[6].set_super_smooth(true);
    let table = [
        ("path.convertSegmentToCurve", json!({"segments": [[0, 0]]}), waiting, vec![3]),
        ("path.convertNodes", json!({"points": [[0, 3]], "to": "corner"}), marked(0.0, 0.0), vec![]),
        ("path.deleteAndBreak", json!({"segments": [[0, 6]]}), marked(0.0, 0.0), vec![]),
    ];
    for (id, more, path, left) in table {
        let mut s = one(path);
        let mut p = json!({"glyph": "e", "layer": "thin"});
        p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        run(&mut s, id, p);
        let now = paths(&s, "thin");
        assert_eq!(now.iter().flat_map(marks).collect::<Vec<usize>>(), left, "{id}");
        for node in now.iter().flat_map(|p| &p.nodes).filter(|n| !n.is_super_smooth()) {
            assert_eq!((node.x.fract(), node.y.fract()), (0.0, 0.0), "{id}: on the grid");
        }
    }
}

#[test]
fn remove_overlap_leaves_an_untouched_path_as_it_is_drawn() {
    let alone = marked(-1000.0, 0.0);
    let mut s = session(vec![alone.clone(), marked(0.0, 0.0), Path::rect(300.0, 200.0, 700.0, 350.0)], vec![]);
    let place = marked(0.0, 0.0).effective_place(3).unwrap();
    run(&mut s, "path.removeOverlap", json!({"glyph": "e", "layer": "thin"}));
    let now = paths(&s, "thin");
    assert_eq!(now.len(), 2, "{now:?}");
    assert!(now.contains(&alone), "drawn and marked: {now:?}");
    let joined = now.iter().find(|p| **p != alone).unwrap();
    assert!(marks(joined).is_empty());
    assert!(joined.nodes.iter().any(|n| n.on_curve() && n.point().distance(place) < 1.0), "an ordinary node where the outline was: {joined:?}");

    // Nothing to combine: nothing changes.
    let mut s = one(alone.clone());
    let before = s.documents()[0].font.clone();
    run(&mut s, "path.removeOverlap", json!({"glyph": "e", "layer": "thin"}));
    assert!(Arc::ptr_eq(&before, &s.documents()[0].font));
}

/// Opening a closed path at a node adds the segment before the node back as a path of its own.
#[test]
fn opening_a_path_keeps_the_outline_and_the_mark_of_the_node_beside() {
    for (at, marks_left) in [(6, 1), (3, 0)] {
        let mut s = one(marked(0.0, 0.0));
        let base = json!({"glyph": "e", "layer": "thin"});
        let steps = glyphcraft_tools::draw::open_steps(&marked(0.0, 0.0), base.as_object().unwrap(), (0, at), 1).unwrap();
        run(&mut s, "command.batch", json!({"label": "Open Path", "steps": steps}));
        let now = paths(&s, "thin");
        assert_eq!((now.len(), now[0].closed, now[0].nodes.len()), (1, false, 8), "{at}: {now:?}");
        assert_eq!(marks(&now[0]).len(), marks_left, "{at}");
        assert!(apart(&now[0], &marked(0.0, 0.0)) < 1.5, "{at}");
    }
}

#[test]
fn attributes_and_node_lists_carry_the_mark() {
    let mut s = session(vec![marked(0.0, 0.0), bowl(1000.0, 0.0)], vec![]);
    let copied = run(&mut s, "edit.copyAttributes", json!({"glyph": "e", "layer": "thin", "points": [[0, 3]]}));
    run(&mut s, "edit.pasteAttributes", json!({"glyph": "e", "layer": "thin", "points": [[1, 3], [1, 6]], "text": copied["text"]}));
    assert_eq!(marks(&paths(&s, "thin")[1]), [3], "not the node beside a line");

    let seen = run(&mut s, "layer.inspect", json!({"glyph": "e", "layer": "thin"}));
    let nodes = seen["shapes"][0]["nodes"].clone();
    assert_eq!((nodes[3]["superSmooth"].clone(), nodes[6]["superSmooth"].clone()), (json!(true), json!(false)));
    run(&mut s, "path.addPath", json!({"glyph": "e", "layer": "thin", "nodes": nodes}));
    let made = paths(&s, "thin").pop().unwrap();
    assert_eq!(marks(&made), [3]);
    run(&mut s, "path.setNodes", json!({"glyph": "e", "layer": "thin", "shapes": [1], "nodes": nodes}));
    assert_eq!(paths(&s, "thin")[1].nodes, made.nodes);
}

#[test]
fn a_corner_component_stays_on_a_marked_node() {
    let mut s = one(marked(0.0, 0.0));
    s.edit("fixture", |f: &mut Font| {
        // A closed path counts its nodes with the start node last there.
        f.glyph_mut("e")?.layers[0].info.hints.push(CornerHint::new("_corner.a", 0, 2).to_hint());
        Ok(())
    })
    .unwrap();
    run(&mut s, "path.insertNode", json!({"glyph": "e", "layer": "thin", "segment": [0, 3], "t": 0.5}));
    let l = layer(&s, "thin");
    let target = corner_hint(&l.info.hints[0]).unwrap().unwrap().target;
    assert_eq!((marks(&paths(&s, "thin")[0]), target), (vec![6], CornerTarget::Node { shape: 0, node: 5 }));
}

#[test]
fn a_layer_made_between_two_masters_passes_between_their_outlines() {
    let (thin, black) = (marked(0.0, 0.0), marked(0.0, 40.0));
    let middle = thin.effective_place(3).unwrap().midpoint(black.effective_place(3).unwrap());
    let mut s = session(vec![thin], vec![black]);
    let id = run(&mut s, "layers.addIntermediate", json!({"glyph": "e", "location": {"wght": 500}}))["layer"].as_str().unwrap().to_string();
    let made = paths(&s, &id).remove(0);
    let place = made.resolved().nodes[3].point();
    assert!(place.distance(middle) <= 1.0, "{place:?} {middle:?}");
    if made.nodes[3].is_super_smooth() {
        assert!(made.effective_place(3).unwrap().distance(made.nodes[3].point()) <= 0.5, "marked only where that moves nothing");
    }
    run(&mut s, "layers.reInterpolate", json!({"glyph": "e", "layer": id}));
    assert!(paths(&s, &id)[0].resolved().nodes[3].point().distance(middle) <= 1.0);
}

#[test]
fn the_display_lists_where_the_outline_passes_a_marked_node() {
    let mut s = one(marked(0.0, 0.0));
    let shown = run(&mut s, "layer.display", json!({"glyph": "e", "layer": "thin", "nodeMarks": true}));
    let place = marked(0.0, 0.0).effective_place(3).unwrap();
    assert_eq!(shown["nodeMarks"]["superSmooth"], json!([{"node": [0, 3], "place": [place.x, place.y]}]));
}

/// The handles of a marked node decide where the outline passes it, and with it what a percentage of their curve is.
#[test]
fn a_handle_length_beside_a_marked_node_is_the_one_asked_for() {
    let curve = json!({"glyph": "e", "layer": "thin", "segments": [[0, 6]]});
    let with = |key: &str, value: f64| {
        let mut p = curve.clone();
        p[key] = json!(value);
        p
    };
    for (id, params) in [("fitCurve.setHandleLength", with("percent", 80.0)), ("path.setCurveTension", with("tension", 80.0))] {
        let mut s = one(marked(0.0, 0.0));
        run(&mut s, id, params.clone());
        let read = run(&mut s, "fitCurve.getHandleLength", curve.clone());
        let percents: Vec<f64> = read["segments"][0]["percents"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
        assert!(percents.iter().all(|p| (p - 80.0).abs() < 1.0), "{id}: {percents:?}");
        let first = paths(&s, "thin").remove(0);
        run(&mut s, id, params);
        let again = paths(&s, "thin").remove(0);
        let far = first.nodes.iter().zip(&again.nodes).map(|(a, b)| a.point().distance(b.point())).fold(0.0, f64::max);
        assert!(far <= 1.5, "{id} again: {far}");
    }
}

/// Where no handles give what is asked for beside a marked node, they are not driven further and further away.
#[test]
fn handle_lengths_that_nothing_gives_stay_near_the_drawing() {
    let points = [(-79.0, 169.0), (-45.0, 56.0), (-68.0, 0.0), (0.0, 0.0), (36.0, 0.0), (130.0, 235.0), (149.0, 360.0)];
    let mut path = marked(0.0, 0.0);
    path.nodes.iter_mut().zip(points).for_each(|(node, (x, y))| (node.x, node.y) = (x, y));
    for (id, key) in [("fitCurve.setHandleLength", "percent"), ("path.setCurveTension", "tension")] {
        let mut s = one(path.clone());
        let mut params = json!({"glyph": "e", "layer": "thin", "segments": [[0, 3], [0, 6]]});
        params[key] = json!(55.0);
        run(&mut s, id, params);
        let far = paths(&s, "thin")[0].nodes[2..5].iter().map(|n| n.point().to_vec2().hypot()).fold(0.0, f64::max);
        assert!(far <= 150.0, "{id}: {far}");
    }
}

#[test]
fn a_map_that_moves_nothing_leaves_a_marked_node_as_it_is_drawn() {
    let mut s = one(marked(0.0, 0.0));
    let params = json!({"glyph": "e", "layer": "thin", "x": "x", "y": "y"});
    // It may say that nothing moved.
    let _ = s.execute("filter.nonLinearTransform", &params);
    assert_eq!(paths(&s, "thin"), [marked(0.0, 0.0)]);
}

#[test]
fn a_marked_node_slides_as_far_as_its_place_in_the_outline() {
    let mut s = one(marked(0.0, 0.0));
    let from = marked(0.0, 0.0).effective_place(3).unwrap();
    let out = run(&mut s, "path.slideNode", json!({"glyph": "e", "layer": "thin", "node": [0, 3], "distance": 40.0}));
    let to = Point::new(out["node"][0].as_f64().unwrap(), out["node"][1].as_f64().unwrap());
    let node = paths(&s, "thin")[0].nodes[3].clone();
    let by = to - from;
    assert_eq!((node.x, node.y), (by.x.round(), by.y.round()));
    assert!(node.is_super_smooth() && by.x > 30.0, "{by:?}");
}
