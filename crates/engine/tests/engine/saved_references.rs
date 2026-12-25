//! What a font keeps that names nodes and shapes by number stays on them through every edit: a stem hint, an instruction, a corner
//! component, the links of a local guide, a global guide and a metric line, and a stored selection, all in one letter.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::corner::{CornerHint, CornerTarget, corner_hint};
use glyphcraft_engine::model::guide_data::{self, Link, MetricLine};
use glyphcraft_engine::model::{Axis, Background, Component, Font, Layer, Master, Node, NodeKind, Path, PerAxis, Shape};
use glyphcraft_hinting::{
    Direction, Edge, NodeOrder, NodeRef, PsHint, TtInstruction, TtKind, TtPoint, ZoneRef, ps_hints, set_ps_hints, set_tt_instructions,
    tt_instructions,
};
use serde_json::{Value, json};

/// What [`letter`] keeps, each with the place it is on.
const ALL: [&str; 10] = [
    "stem 300 0",
    "stem 300 500",
    "snap 200 700",
    "corner 400 500",
    "guide 100 700",
    "global 300 500",
    "line 200 0",
    "stored 100 0",
    "stored 400 0",
    "stored B",
];

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn node(path: usize, node: usize) -> Edge {
    Edge::Node(NodeRef::new(path, node))
}

/// The letter A: a path, a component of B and another path, so that counting the paths and counting the shapes differ.
fn letter() -> Session {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        font.add_glyph("_corner.serif", Vec::new(), 600.0)?;
        let points = [(0.0, 50.0), (-50.0, 50.0), (-50.0, 0.0), (25.0, 0.0)];
        let corner = Path::new(false, points.iter().map(|&(x, y)| Node::new(x, y, NodeKind::Line)).collect());
        font.glyph_mut("_corner.serif")?.layer_mut("m01").unwrap().shapes = vec![Shape::Path(corner)];
        font.glyph_mut("B")?.layer_mut("m01").unwrap().shapes = vec![Shape::Path(Path::rect(500.0, 0.0, 560.0, 60.0))];
        let mut g = font.glyph_mut("A")?;
        let layer = g.layer_mut("m01").unwrap();
        layer.shapes = vec![
            Shape::Path(Path::rect(100.0, 0.0, 200.0, 700.0)),
            Shape::Component(Component::new("B", 0.0, 0.0)),
            Shape::Path(Path::rect(300.0, 0.0, 400.0, 500.0)),
        ];
        set_ps_hints(layer, &[PsHint::stem(true, node(1, 0), node(1, 3))]).unwrap();
        let on = TtPoint::Node(NodeRef::new(0, 2));
        set_tt_instructions(layer, &[TtInstruction::new(TtKind::Snap { zone: ZoneRef::Auto }, Direction::Vertical, on)]).unwrap();
        // A file counts the start node last: this is node 2.
        layer.info.hints.push(CornerHint::new("_corner.serif", 2, 1).to_hint());
        drop(g);
        let line = MetricLine { metric: 2, zone: false };
        guide_data::set_line_links(&mut Arc::make_mut(&mut font.masters)[0], &[(line, Link::global("A", 0, 1))]).unwrap();
        Ok(())
    })
    .unwrap();
    let local = run(&mut s, "guide.add", json!({"glyph": "A", "x": 100, "angle": 90}))["guide"].clone();
    run(&mut s, "guide.makePowerGuide", json!({"glyph": "A", "guides": [local], "nodes": [[0, 3]]}));
    let global = run(&mut s, "guide.addGlobal", json!({"x": 300, "angle": 90}))["guide"].clone();
    run(&mut s, "guide.makePowerGuide", json!({"glyph": "A", "guides": [global], "nodes": [[2, 3]]}));
    run(&mut s, "edit.storeSelection", json!({"glyph": "A", "name": "feet", "points": [[0, 0], [2, 1]], "shapes": [1]}));
    assert_eq!(held(&mut s), ALL);
    s
}

fn layer(s: &Session) -> Layer {
    s.font().unwrap().glyph("A").unwrap().layer("m01").unwrap().clone()
}

/// Everything in A that names a node or shape, with what it names.
fn held(s: &mut Session) -> Vec<String> {
    let stored = s.query("edit.getStoredSelections", &json!({"glyph": "A"})).unwrap();
    let l = layer(s);
    let of = |what: &str, shape: usize, node: usize| match l.shapes.get(shape) {
        Some(Shape::Path(p)) => p.nodes.get(node).map_or(format!("{what} nothing"), |n| format!("{what} {} {}", n.x, n.y)),
        Some(Shape::Component(c)) => format!("{what} {}", c.glyph),
        _ => format!("{what} nothing"),
    };
    let paths: Vec<usize> = (0..l.shapes.len()).filter(|i| matches!(l.shapes[*i], Shape::Path(_))).collect();
    let mut out = Vec::new();
    for (_, hint) in ps_hints(&l).unwrap() {
        for edge in [Some(hint.origin), hint.other].into_iter().flatten() {
            out.push(match edge {
                Edge::Node(r) => of("stem", paths[r.path], r.node),
                Edge::Value(v) => format!("stem at {v}"),
            });
        }
    }
    for (_, instruction) in tt_instructions(&l).unwrap() {
        let TtPoint::Node(r) = instruction.target else { panic!("not on a node") };
        out.push(of("snap", paths[r.path], r.node));
    }
    for corner in l.info.hints.iter().filter_map(|hint| corner_hint(hint).ok().flatten()) {
        let CornerTarget::Node { shape, node } = corner.target else { panic!("not on a node") };
        let path = paths.iter().position(|at| *at == shape).unwrap();
        out.push(of("corner", shape, NodeOrder::of(&l).to_model(NodeRef::new(path, node)).node));
    }
    out.extend(l.info.guides.iter().flat_map(guide_data::links).map(|link| of("guide", link.shape, link.node)));
    let master = &s.font().unwrap().masters[0];
    out.extend(master.guides.iter().flat_map(guide_data::links).map(|link| of("global", link.shape, link.node)));
    out.extend(guide_data::line_links(master).into_iter().map(|(_, link)| of("line", link.shape, link.node)));
    let index = |v: &Value| usize::try_from(v.as_u64().unwrap()).unwrap();
    for entry in stored["selections"].as_array().unwrap() {
        out.extend(entry["points"].as_array().unwrap().iter().map(|at| of("stored", index(&at[0]), index(&at[1]))));
        out.extend(entry["shapes"].as_array().unwrap().iter().map(|at| of("stored", index(at), 0)));
    }
    out
}

fn without(gone: &[&str]) -> Vec<&'static str> {
    ALL.into_iter().filter(|one| !gone.contains(one)).collect()
}

#[test]
fn everything_that_names_a_node_or_shape_stays_on_it() {
    let insert = |segment: [usize; 2]| ("path.insertNode", json!({"glyph": "A", "segment": segment}));
    let first = ("path.makeNodeFirst", json!({"glyph": "A", "point": [2, 2]}));
    let reverse = ("path.reverseContours", json!({"glyph": "A"}));
    let order = ("glyph.setShapeOrder", json!({"glyph": "A", "order": [2, 0, 1]}));
    let swap = ("path.swapWithBackground", json!({"glyph": "A"}));
    let delete = |what: Value| {
        let mut params = json!({"glyph": "A"});
        params.as_object_mut().unwrap().extend(what.as_object().unwrap().clone());
        ("edit.delete", params)
    };
    let with_decompose = |glyph: &str| ("glyph.removeGlyph", json!({"glyphs": [glyph], "components": "decompose"}));
    // The steps, and what they take away with the node or shape it is on.
    #[allow(clippy::type_complexity)]
    let cases: Vec<(Vec<(&str, Value)>, Vec<&str>)> = vec![
        (vec![insert([0, 1])], vec![]),
        (vec![insert([2, 1])], vec![]),
        (vec![first.clone()], vec![]),
        (vec![reverse.clone()], vec![]),
        (vec![order.clone()], vec![]),
        (vec![insert([2, 1]), reverse.clone(), first, order.clone(), insert([0, 2])], vec![]),
        (vec![swap.clone(), swap], vec!["global 300 500", "line 200 0"]),
        (vec![delete(json!({"shapes": [1]}))], vec!["stored B"]),
        (vec![delete(json!({"shapes": [0]}))], vec!["snap 200 700", "guide 100 700", "line 200 0", "stored 100 0"]),
        (vec![delete(json!({"points": [[0, 1]]}))], vec!["line 200 0"]),
        (vec![("path.deleteAndBreak", json!({"glyph": "A", "points": [[2, 1]]}))], vec!["stored 400 0"]),
        (vec![order, delete(json!({"points": [[1, 1]]})), reverse], vec!["line 200 0"]),
        (vec![with_decompose("B")], vec!["stored B"]),
        (vec![with_decompose("_corner.serif")], vec!["corner 400 500"]),
        (vec![("glyph.removeGlyph", json!({"glyphs": ["B", "_corner.serif"], "components": "remove"}))], vec!["corner 400 500", "stored B"]),
    ];
    for (steps, gone) in cases {
        let expected = without(&gone);
        // One command after another, and all of them as one step.
        let mut s = letter();
        for (id, params) in &steps {
            run(&mut s, id, params.clone());
        }
        assert_eq!(held(&mut s), expected, "{steps:?}");
        for _ in &steps {
            run(&mut s, "edit.undo", json!({}));
        }
        assert_eq!(held(&mut s), ALL, "{steps:?} undone");
        for _ in &steps {
            run(&mut s, "edit.redo", json!({}));
        }
        assert_eq!(held(&mut s), expected, "{steps:?} redone");

        let mut s = letter();
        let listed: Vec<Value> = steps.iter().map(|(id, params)| json!({"command": id, "params": params})).collect();
        run(&mut s, "command.batch", json!({"steps": listed}));
        assert_eq!(held(&mut s), expected, "{steps:?} in a batch");
    }
}

/// While the letter is swapped with its background, what belongs to the drawing goes along with it, whatever becomes of the drawing
/// that is in front meanwhile. A global guide and a metric line can only name what is in front and lose their links.
#[test]
fn what_names_the_drawing_goes_to_the_background_with_it() {
    let mut s = letter();
    let out = run(&mut s, "path.swapWithBackground", json!({"glyph": "A"}));
    assert_eq!(out["hintUpkeep"]["removed"].as_array().unwrap().len(), 2, "{out}");
    let l = layer(&s);
    assert!(l.shapes.is_empty() && l.info.hints.is_empty() && l.info.guides.is_empty());
    for (id, params) in [
        ("path.addRectangle", json!({"x": 0, "y": 0, "width": 50, "height": 50})),
        ("path.insertNode", json!({"segment": [0, 0]})),
        ("path.insertNode", json!({"side": "background", "segment": [2, 1]})),
        ("path.insertNode", json!({"side": "background", "segment": [0, 1]})),
        ("glyph.setShapeOrder", json!({"side": "background", "order": [2, 0, 1]})),
        ("path.swapWithBackground", json!({})),
    ] {
        let mut params = params;
        params["glyph"] = json!("A");
        run(&mut s, id, params);
    }
    assert_eq!(held(&mut s), without(&["global 300 500", "line 200 0"]));
}

/// Two nodes at one place that become one: what names the one that goes names the other one then.
#[test]
fn what_names_a_node_that_becomes_one_with_another_goes_over_to_that() {
    let open = |points: &[(f64, f64)]| Path::new(false, points.iter().map(|&(x, y)| Node::new(x, y, NodeKind::Line)).collect());
    let boxes = || vec![Path::rect(100.0, 0.0, 200.0, 700.0), Path::rect(100.0, 0.0, 400.0, 100.0)];
    let ends = vec![open(&[(300.0, 50.0), (400.0, 0.0), (100.0, 0.0)]), open(&[(100.0, 0.0), (0.0, 200.0), (100.0, 300.0)])];
    // The paths, the node that goes, which is at (100, 0), one that stays in the first path, and the command.
    let cases = [
        (boxes(), (1, 0), 3, "path.removeOverlap", json!({})),
        (boxes(), (1, 0), 3, "transform.booleanUnion", json!({"shapes": [0, 1]})),
        (ends, (1, 0), 1, "path.connectNodes", json!({"points": [[0, 2], [1, 0]]})),
        (vec![open(&[(100.0, 0.0), (400.0, 0.0), (400.0, 300.0), (100.0, 0.0)])], (0, 3), 1, "path.closeOpenPaths", json!({"shapes": [0]})),
        (vec![open(&[(400.0, 0.0), (100.0, 0.0), (100.0, 0.0), (100.0, 300.0)])], (0, 2), 3, "path.tidyUpPaths", json!({})),
    ];
    for (paths, (shape, at), stays, command, params) in cases {
        let mut s = Session::with_document();
        s.edit("setup", |font| {
            let mut g = font.glyph_mut("A")?;
            let layer = g.layer_mut("m01").unwrap();
            layer.shapes = paths.iter().cloned().map(Shape::Path).collect();
            set_ps_hints(layer, &[PsHint::stem(true, node(shape, at), node(0, stays))]).unwrap();
            let on = TtPoint::Node(NodeRef::new(shape, at));
            set_tt_instructions(layer, &[TtInstruction::new(TtKind::Snap { zone: ZoneRef::Auto }, Direction::Vertical, on)]).unwrap();
            Ok(())
        })
        .unwrap();
        let global = run(&mut s, "guide.addGlobal", json!({"x": 100, "angle": 90}))["guide"].clone();
        run(&mut s, "guide.makePowerGuide", json!({"glyph": "A", "guides": [global], "nodes": [[shape, at]]}));
        run(&mut s, "edit.storeSelection", json!({"glyph": "A", "name": "corner", "points": [[shape, at]]}));
        let before = held(&mut s);
        assert_eq!((before.len(), &before[2..]), (5, &["snap 100 0", "global 100 0", "stored 100 0"].map(String::from)[..]), "{command}");
        let nodes = |l: &Layer| -> usize { l.shapes.iter().map(|shape| if let Shape::Path(path) = shape { path.nodes.len() } else { 0 }).sum() };
        let count = nodes(&layer(&s));
        let mut params = params;
        params["glyph"] = json!("A");
        let out = run(&mut s, command, params);
        assert!(nodes(&layer(&s)) != count, "{command}: a node went");
        assert_eq!(held(&mut s), before, "{command}: {out}");
        assert_eq!(out["hintUpkeep"], Value::Null, "{command}: nothing was moved or removed");
    }
}

/// A super-smooth node is drawn at one place and passed by the outline at another, where an edit writes it that splits a curve beside
/// it, unites its path with another one or draws the outline anew. What names it stays on it.
#[test]
fn what_names_a_super_smooth_node_stays_on_it_at_both_its_places() {
    let points = [(-300.0, 300.0), (-300.0, 120.0), (-100.0, 0.0), (0.0, 0.0), (250.0, 0.0), (400.0, 150.0), (400.0, 400.0)];
    let kind = |i: usize| match i {
        0 => NodeKind::Line,
        3 | 6 => NodeKind::Curve,
        _ => NodeKind::OffCurve,
    };
    let mut bowl = Path::new(true, points.iter().enumerate().map(|(i, &(x, y))| Node::new(x, y, kind(i))).collect());
    bowl.nodes[3].set_super_smooth(true);
    let place = bowl.effective_place(3).unwrap();
    assert!(place.x.abs() > 1.0, "not where it is drawn: {place:?}");
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        let mut g = font.glyph_mut("A")?;
        let layer = g.layer_mut("m01").unwrap();
        layer.shapes = vec![Shape::Path(bowl.clone()), Shape::Path(Path::rect(300.0, 200.0, 700.0, 350.0))];
        set_ps_hints(layer, &[PsHint::stem(false, node(0, 3), Edge::Value(50.0))]).unwrap();
        Ok(())
    })
    .unwrap();
    for (command, params) in [("guide.add", json!({"glyph": "A", "x": 0, "angle": 90})), ("guide.addGlobal", json!({"x": 0, "angle": 90}))] {
        let guide = run(&mut s, command, params)["guide"].clone();
        run(&mut s, "guide.makePowerGuide", json!({"glyph": "A", "guides": [guide], "nodes": [[0, 3]]}));
    }
    run(&mut s, "edit.storeSelection", json!({"glyph": "A", "name": "bottom", "points": [[0, 3]]}));
    let named = |x: f64, y: f64| {
        vec![format!("stem {x} {y}"), "stem at 50".into(), format!("guide {x} {y}"), format!("global {x} {y}"), format!("stored {x} {y}")]
    };
    let drawn = named(0.0, 0.0);
    assert_eq!(held(&mut s), drawn);
    // The node of the outline where the super-smooth one is now.
    let in_the_outline = |s: &Session| {
        let paths = layer(s).shapes;
        let nodes = paths.iter().flat_map(|shape| if let Shape::Path(path) = shape { path.nodes.as_slice() } else { &[] });
        let found: Vec<(f64, f64)> = nodes.filter(|n| n.on_curve() && n.point().distance(place) < 1.0).map(|n| (n.x, n.y)).collect();
        assert_eq!(found.len(), 1, "{paths:?}");
        named(found[0].0, found[0].1)
    };

    let mut states = vec![drawn];
    for (id, params) in [("path.insertNode", json!({"glyph": "A", "segment": [0, 3], "t": 0.4})), ("path.removeOverlap", json!({"glyph": "A"}))] {
        let out = run(&mut s, id, params);
        assert_eq!(out["hintUpkeep"], Value::Null, "{id}: nothing was moved or removed");
        states.push(in_the_outline(&s));
        assert_eq!(Some(&held(&mut s)), states.last(), "{id}");
    }
    for state in states.iter().rev().skip(1) {
        run(&mut s, "edit.undo", json!({}));
        assert_eq!(&held(&mut s), state, "undone");
    }
    for state in &states[1..] {
        run(&mut s, "edit.redo", json!({}));
        assert_eq!(&held(&mut s), state, "redone");
    }
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "edit.undo", json!({}));

    // The outline without any ids, as a script or a plug-in writes it, and with one node more before the first.
    s.edit("draw anew", |font| {
        let mut nodes: Vec<Node> = bowl.resolved().nodes.iter().cloned().map(Node::anew).collect();
        nodes.insert(0, Node::new(50.0, 350.0, NodeKind::Line));
        font.glyph_mut("A")?.layer_mut("m01").unwrap().shapes[0] = Shape::Path(Path::new(true, nodes));
        Ok(())
    })
    .unwrap();
    assert_eq!(held(&mut s), in_the_outline(&s));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(held(&mut s), states[0]);
    run(&mut s, "edit.redo", json!({}));
    assert_eq!(held(&mut s), in_the_outline(&s));
}

/// Two outlines that touch in one node, which both have after the edit: each path keeps its own nodes.
#[test]
fn paths_that_touch_in_a_node_can_be_united() {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        let boxes = [(100.0, 100.0, 200.0, 200.0), (0.0, 0.0, 100.0, 100.0), (150.0, 150.0, 250.0, 250.0)];
        font.glyph_mut("A")?.layer_mut("m01").unwrap().shapes = boxes.map(|(a, b, c, d)| Shape::Path(Path::rect(a, b, c, d))).to_vec();
        Ok(())
    })
    .unwrap();
    run(&mut s, "path.removeOverlap", json!({"glyph": "A"}));
}

/// Fitted attachments and decomposed components get nodes of their own also where the layer has a background.
#[test]
fn a_glyph_can_be_removed_from_a_letter_with_a_background() {
    let mut s = letter();
    s.edit("background", |font| {
        let mut g = font.glyph_mut("A")?;
        let layer = g.layer_mut("m01").unwrap();
        layer.info.background = Some(Background { shapes: vec![Shape::Path(Path::rect(0.0, 0.0, 10.0, 10.0))], ..Background::default() });
        Ok(())
    })
    .unwrap();
    let background = layer(&s).info.background.clone();
    run(&mut s, "glyph.removeGlyph", json!({"glyphs": ["B", "_corner.serif"], "components": "decompose"}));
    assert_eq!(held(&mut s), without(&["corner 400 500", "stored B"]));
    assert_eq!(layer(&s).info.background, background);
}

/// An edit that inserts a node and puts one end of a stem on it: the other end follows its node all the same.
#[test]
fn a_hint_changed_by_the_edit_keeps_what_the_edit_left() {
    let mut s = Session::with_document();
    let edit = |s: &mut Session, change: &dyn Fn(&mut Layer)| {
        s.edit("edit", |font| {
            change(font.glyph_mut("A")?.layer_mut("m01").unwrap());
            Ok(())
        })
        .unwrap();
    };
    edit(&mut s, &|layer| {
        layer.shapes = vec![Shape::Path(Path::rect(300.0, 0.0, 400.0, 500.0))];
        set_ps_hints(layer, &[PsHint::stem(true, node(0, 1), node(0, 2))]).unwrap();
    });
    edit(&mut s, &|layer| {
        if let Shape::Path(path) = &mut layer.shapes[0] {
            path.nodes.insert(1, Node::new(350.0, 0.0, NodeKind::Line));
        }
        // The first end says what it said; the second one names the new node.
        let family = layer.info.hints[0].family;
        let order = NodeOrder::of(layer);
        layer.info.hints[0].value = PsHint::stem(true, node(0, 1), node(0, 1)).to_hint(family, &order).value;
    });
    assert_eq!(held(&mut s), ["stem 400 0", "stem 350 0"]);
}

/// A hint an edit adds with the numbers of one that is there names what it says.
#[test]
fn a_hint_that_is_new_stands_as_it_is_written() {
    let mut s = letter();
    s.edit("edit", |font| {
        let mut g = font.glyph_mut("A")?;
        let layer = g.layer_mut("m01").unwrap();
        if let Shape::Path(path) = &mut layer.shapes[0] {
            path.nodes.insert(1, Node::new(150.0, 0.0, NodeKind::Line));
        }
        let hint = PsHint::stem(true, node(0, 1), node(0, 3)).to_hint(layer.info.hints[0].family, &NodeOrder::of(layer));
        layer.info.hints.insert(0, hint);
        Ok(())
    })
    .unwrap();
    let on = held(&mut s);
    assert_eq!(on[..4], ["stem 150 0", "stem 200 700", "stem 300 0", "stem 300 500"]);
    assert_eq!(on[2..], ALL);
}

/// The outline of another layer in the place of the letter's own, whose hints and links stay.
#[test]
fn hints_stay_when_the_outline_of_another_layer_takes_the_place_of_theirs() {
    let mut s = letter();
    s.edit("backup", |font| {
        let mut g = font.glyph_mut("A")?;
        let mut copy = g.layer("m01").unwrap().clone();
        copy.id = "backup".into();
        copy.info.hints.clear();
        g.layers.push(copy);
        Ok(())
    })
    .unwrap();
    for id in ["path.insertNode", "path.reverseContours"] {
        run(&mut s, id, if id == "path.insertNode" { json!({"glyph": "A", "segment": [2, 1]}) } else { json!({"glyph": "A"}) });
    }
    run(&mut s, "edit.copyLayerToLayer", json!({"glyphs": ["A"], "from": "backup", "to": "m01"}));
    assert_eq!(held(&mut s), ALL);
}

/// Mirrored with its corner, a path is reversed, and the corner sits on the same node. Mirrored again, all is as it was.
#[test]
fn mirroring_keeps_everything_on_its_node() {
    let mut s = letter();
    let shapes = json!({"glyph": "A", "shapes": [0, 2]});
    run(&mut s, "transform.mirrorHorizontal", shapes.clone());
    let mirrored: Vec<String> = ALL
        .iter()
        .map(|one| match one.split(' ').collect::<Vec<_>>()[..] {
            [what, x, y] => format!("{what} {} {y}", 500 - x.parse::<i32>().unwrap()),
            _ => one.to_string(),
        })
        .collect();
    assert_eq!(held(&mut s), mirrored);
    run(&mut s, "transform.mirrorHorizontal", shapes);
    assert_eq!(held(&mut s), ALL);
}

/// An empty folder of its own for a test.
fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-references-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// [`letter`] opened from a file.
fn saved(name: &str) -> (PathBuf, PathBuf, Session) {
    let dir = folder(name);
    let path = dir.join("Test.glyphspackage");
    run(&mut letter(), "file.saveAs", json!({ "path": path }));
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": path }));
    assert_eq!(held(&mut s), ALL);
    (dir, path, s)
}

/// Nodes are inserted before some of those that are named, and the shapes get another order, so that every number is another one.
fn change(s: &mut Session) {
    run(s, "path.insertNode", json!({"glyph": "A", "segment": [2, 1]}));
    run(s, "path.insertNode", json!({"glyph": "A", "segment": [0, 1]}));
    run(s, "glyph.setShapeOrder", json!({"glyph": "A", "order": [2, 0, 1]}));
}

#[test]
fn an_earlier_state_put_back_names_what_it_named() {
    let (dir, path, _) = saved("back");
    let backs = [
        ("file.revertGlyph", json!({"glyphs": ["A"]})),
        ("file.revertToSaved", json!({})),
        ("document.mergeFromFile", json!({"path": path, "take": "all"})),
        ("document.takeFrom", json!({"glyphs": ["A"]})),
        ("document.takeFrom", json!({"path": path, "glyphs": ["A"]})),
    ];
    for (id, params) in backs {
        let mut s = Session::new();
        run(&mut s, "file.open", json!({ "path": path }));
        change(&mut s);
        assert_eq!(held(&mut s), ALL);
        assert_ne!(layer(&s).shapes.len(), 0);
        run(&mut s, id, params);
        assert_eq!(held(&mut s), ALL, "{id}");
        run(&mut s, "path.insertNode", json!({"glyph": "A", "segment": [2, 1]}));
        assert_eq!(held(&mut s), ALL, "an edit after {id}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_version_put_back_names_what_it_named() {
    let (dir, _, mut s) = saved("version");
    s.set_versions_dir(Some(dir.join("Versions")));
    run(&mut s, "settings.set", json!({"id": "user.useVersions", "value": true}));
    let saved = layer(&s).shapes;
    change(&mut s);
    run(&mut s, "file.save", json!({}));
    let versions = run(&mut s, "file.listVersions", json!({}));
    run(&mut s, "file.revertTo", json!({"version": versions["versions"][0]["version"]}));
    assert_eq!(layer(&s).shapes, saved);
    assert_eq!(held(&mut s), ALL);
    change(&mut s);
    assert_eq!(held(&mut s), ALL, "edits after it");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The drawing of another document takes the place of the letter's own, whose hints stay.
#[test]
fn hints_stay_when_the_drawing_comes_from_another_document() {
    let (left, _, _) = saved("left");
    let (right, _, _) = saved("right");
    let mut s = Session::new();
    for dir in [&left, &right] {
        run(&mut s, "file.open", json!({ "path": dir.join("Test.glyphspackage") }));
    }
    change(&mut s);
    let sides = json!({"left": {"document": 0}, "right": {"document": 1}, "row": {"category": "glyph", "key": "A"}});
    run(&mut s, "compareFonts.useLeft", sides);
    assert_eq!(layer(&s).shapes, s.documents()[0].font.glyph("A").unwrap().layer("m01").unwrap().shapes);
    assert_eq!(held(&mut s), ALL);
    for dir in [left, right] {
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Both documents have the same guide, linked to a node that is another one in the drawing it goes to.
#[test]
fn a_guide_both_documents_have_names_what_it_names_in_the_drawing_taken() {
    let (left, _, _) = saved("guide-left");
    let (right, _, _) = saved("guide-right");
    let mut s = Session::new();
    for dir in [&left, &right] {
        run(&mut s, "file.open", json!({ "path": dir.join("Test.glyphspackage") }));
    }
    s.edit("edit", |font| {
        let mut g = font.glyph_mut("A")?;
        if let Shape::Path(path) = &mut g.layer_mut("m01").unwrap().shapes[0] {
            path.nodes[3].y = 750.0;
            path.nodes.push(Node::new(100.0, 350.0, NodeKind::Line));
        }
        Ok(())
    })
    .unwrap();
    let sides = json!({"left": {"document": 0}, "right": {"document": 1}, "row": {"category": "glyph", "key": "A"}});
    run(&mut s, "compareFonts.useLeft", sides);
    assert_eq!(held(&mut s), ALL);
    for dir in [left, right] {
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// The drawing between two others that are as the letter was takes the place of its own, whose hints and links stay.
#[test]
fn hints_stay_when_the_drawing_is_interpolated_again() {
    let mut s = letter();
    s.edit("masters", |font| {
        font.axes.edit().push(Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() });
        let first = font.masters[0].clone();
        let at = |id: &str, weight: f64| Master { id: id.into(), name: id.into(), location: PerAxis::as_read(vec![weight]), ..first.clone() };
        *Arc::make_mut(&mut font.masters) = vec![at("m01", 400.0), at("m02", 100.0), at("m03", 700.0)];
        let names: Vec<_> = font.glyphs.iter().map(|glyph| glyph.name.clone()).collect();
        for name in names {
            let mut glyph = font.glyph_mut(&name)?;
            let Some(own) = glyph.layer("m01").cloned() else { continue };
            for id in ["m02", "m03"] {
                glyph.layers.push(Layer { id: id.into(), master: id.into(), ..own.clone() });
            }
        }
        Ok(())
    })
    .unwrap();
    for (id, params) in [("path.insertNode", json!({"segment": [2, 1]})), ("path.reverseContours", json!({}))] {
        let mut params = params;
        (params["glyph"], params["layer"]) = (json!("A"), json!("m01"));
        run(&mut s, id, params);
    }
    assert_eq!(held(&mut s), ALL);
    run(&mut s, "layers.reInterpolate", json!({"glyph": "A", "layer": "m01"}));
    let glyph = Arc::clone(s.font().unwrap().glyph("A").unwrap());
    assert_eq!(glyph.layer("m01").unwrap().shapes, glyph.layer("m02").unwrap().shapes);
    assert_eq!(held(&mut s), ALL);
}

/// Another program changed the letter in the file. Whether everything is taken from there or the drawing alone, all names what it
/// named: the hints of the drawing have the numbers of the file, and what lies outside of it follows.
#[test]
fn what_another_program_did_to_the_file_leaves_everything_on_its_node() {
    for all in [true, false] {
        let (dir, path, mut s) = saved(if all { "all" } else { "layer" });
        let mut other = Session::new();
        run(&mut other, "file.open", json!({ "path": path }));
        change(&mut other);
        run(&mut other, "file.save", json!({}));
        let accept = if all { json!("all") } else { json!([{"glyph": "A", "layer": "m01"}]) };
        run(&mut s, "file.reviewExternalChanges", json!({ "accept": accept }));
        assert_eq!(layer(&s).shapes, layer(&other).shapes);
        assert_eq!(held(&mut s), ALL, "everything taken: {all}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// The letter was drawn anew here and got more that names its nodes; nobody changed the file. With all of it or the outline alone taken
/// from there, what says the same in the file names what it names there, also where the masters of the file have other ids, or a metric
/// was removed here and the file, saved since, counts the others anew. What only the document has loses its nodes. So does the stem when
/// the outline comes alone: a file counts the first node of a path last, so the node drawn here gave it another number.
#[test]
fn a_letter_taken_back_from_the_file_names_what_it_names_there() {
    let cases = [(true, false, false), (false, false, false), (true, true, false), (false, true, false), (true, false, true), (false, false, true)];
    for (all, other_ids, metric_removed) in cases {
        let (dir, path, mut s) = saved("same");
        if metric_removed {
            run(&mut s, "font.metrics.remove", json!({"metric": 0}));
            run(&mut s, "file.save", json!({}));
            assert_eq!(held(&mut s), ALL);
        }
        let local = run(&mut s, "guide.add", json!({"glyph": "A", "x": 300, "angle": 90}))["guide"].clone();
        run(&mut s, "guide.makePowerGuide", json!({"glyph": "A", "guides": [local], "nodes": [[2, 0]]}));
        let global = run(&mut s, "guide.addGlobal", json!({"x": 200, "angle": 90}))["guide"].clone();
        run(&mut s, "guide.makePowerGuide", json!({"glyph": "A", "guides": [global], "nodes": [[0, 2]]}));
        run(&mut s, "edit.storeSelection", json!({"glyph": "A", "name": "more", "points": [[0, 1]], "shapes": [1]}));
        s.edit("edit", |font| {
            let mut g = font.glyph_mut("A")?;
            let layer = g.layer_mut("m01").unwrap();
            for shape in &mut layer.shapes {
                let Shape::Path(path) = shape else { continue };
                path.nodes.iter_mut().for_each(|node| (node.x, node.y) = (node.x + 7.0, node.y - 20.0));
                path.nodes.push(Node::new(path.nodes[0].x, 250.0, NodeKind::Line));
            }
            layer.shapes.push(Shape::Component(Component::new("B", 30.0, 0.0)));
            Ok(())
        })
        .unwrap();
        if other_ids {
            for file in std::fs::read_dir(&path).unwrap().chain(std::fs::read_dir(path.join("glyphs")).unwrap()) {
                let file = file.unwrap().path();
                if file.is_file() {
                    let text = std::fs::read_to_string(&file).unwrap();
                    std::fs::write(&file, text.replace("m01", "m07")).unwrap();
                }
            }
        }
        let take = if all {
            json!("all")
        } else {
            let found = run(&mut s, "document.compareWithFile", json!({ "path": path }));
            let outlines = found["changes"].as_array().unwrap().iter().filter(|one| one["glyph"] == "A" && one["field"] == "outlines");
            let ids: Vec<Value> = outlines.map(|one| one["id"].clone()).collect();
            assert_eq!(ids.len(), 1, "{found}");
            json!(ids)
        };
        run(&mut s, "document.mergeFromFile", json!({"path": path, "take": take}));
        let mut expected = ALL.to_vec();
        if !all {
            expected[..2].copy_from_slice(&["stem at -20", "stem at 480"]);
            expected.push("stored B");
        }
        assert_eq!(held(&mut s), expected, "everything taken: {all}, other ids: {other_ids}, metric removed: {metric_removed}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// A program that doesn't know links and stored selections drew more nodes and a guide of its own, and left the numbers as they were.
/// They are those of the drawing it found, whether that comes along, came before or stays where it is.
#[test]
fn what_a_program_left_as_it_was_follows_the_nodes() {
    let (layer_alone, masters_alone) = (json!([{"glyph": "A", "layer": "m01"}]), json!([{"part": "masters"}]));
    let takes = [vec![json!("all")], vec![masters_alone.clone(), layer_alone.clone()], vec![layer_alone, masters_alone]];
    for (n, steps) in takes.into_iter().enumerate() {
        let (dir, path, mut s) = saved(&format!("unaware-{n}"));
        let mut other = Session::new();
        run(&mut other, "file.open", json!({ "path": path }));
        let selections = other.font().unwrap().glyph("A").unwrap().info.user_data.clone();
        other
            .edit("draw", |font| {
                let mut g = font.glyph_mut("A")?;
                for shape in &mut g.layer_mut("m01").unwrap().shapes {
                    if let Shape::Path(path) = shape {
                        path.nodes.insert(1, Node::new(path.nodes[0].x + 50.0, 0.0, NodeKind::Line));
                    }
                }
                Ok(())
            })
            .unwrap();
        assert_eq!(held(&mut other), ALL);
        other
            .edit("leave", |font| {
                font.glyph_mut("A")?.info.user_data = selections;
                let master = &mut Arc::make_mut(&mut font.masters)[0];
                guide_data::set_line_links(master, &[(MetricLine { metric: 2, zone: false }, Link::global("A", 0, 1))]).unwrap();
                let mut plain = master.guides[0].clone();
                guide_data::set_links(&mut plain, &[]).unwrap();
                guide_data::set_links(&mut master.guides[0], &[Link::global("A", 2, 3)]).unwrap();
                master.guides.insert(0, plain);
                Ok(())
            })
            .unwrap();
        assert_ne!(held(&mut other), ALL);
        run(&mut other, "file.save", json!({}));
        for accept in &steps {
            run(&mut s, "file.reviewExternalChanges", json!({ "accept": accept }));
            assert_eq!(held(&mut s), ALL, "{accept} of {steps:?}");
        }
        assert_eq!(layer(&s).shapes, layer(&other).shapes);
        assert_eq!(s.font().unwrap().masters[0].guides.len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// Another program changes the letter `s` has open. With `knows_links` it is one that keeps the links and stored selections on their
/// nodes; else it leaves them as they were. With `adds_guide` it draws a global guide of its own. Returns what everything is on in the
/// file then.
fn changed_by_another(path: &std::path::Path, knows_links: bool, adds_guide: bool, change: impl FnOnce(&mut Layer)) -> Vec<String> {
    let mut other = Session::new();
    run(&mut other, "file.open", json!({ "path": path }));
    let selections = other.font().unwrap().glyph("A").unwrap().info.user_data.clone();
    let master = other.font().unwrap().masters[0].clone();
    other
        .edit("draw", |font| {
            change(font.glyph_mut("A")?.layer_mut("m01").unwrap());
            Ok(())
        })
        .unwrap();
    other
        .edit("leave", |font| {
            if !knows_links {
                font.glyph_mut("A")?.info.user_data = selections;
                Arc::make_mut(&mut font.masters)[0] = master;
            }
            if adds_guide {
                let mut plain = font.masters[0].guides[0].clone();
                guide_data::set_links(&mut plain, &[]).unwrap();
                Arc::make_mut(&mut font.masters)[0].guides.push(plain);
            }
            Ok(())
        })
        .unwrap();
    run(&mut other, "file.save", json!({}));
    held(&mut other)
}

/// What another program did to the letter: whether it knows links, the drawing, what everything is on when that is accepted, and how
/// many of the links outside of the drawing are lost with a message.
struct Moved {
    what: &'static str,
    knows_links: bool,
    change: fn(&mut Layer),
    expected: Vec<&'static str>,
    lost: usize,
}

/// Moves named nodes of both paths, and the component.
fn move_some(layer: &mut Layer) {
    for (shape, at, x, y) in [(0, 1, 212.0, -10.0), (2, 1, 412.0, -10.0), (2, 3, 290.0, 515.0)] {
        let Shape::Path(path) = &mut layer.shapes[shape] else { panic!("not a path") };
        (path.nodes[at].x, path.nodes[at].y) = (x, y);
    }
    layer.shapes[1] = Shape::Component(Component { id: layer.shapes[1].id(), ..Component::new("B", 40.0, 5.0) });
}

/// Nodes that were only moved in the file keep all that names them. Where their path got or lost a node as well, nothing says for certain
/// which node is which: the links are gone, with a message, and none is on another node.
#[test]
fn what_was_moved_in_the_file_keeps_its_links_or_loses_them_and_never_gets_others() {
    let mut moved = ALL;
    for (was, now) in
        [("stem 300 500", "stem 290 515"), ("global 300 500", "global 290 515"), ("line 200 0", "line 212 -10"), ("stored 400 0", "stored 412 -10")]
    {
        *moved.iter_mut().find(|one| **one == was).unwrap() = now;
    }
    let cases = [
        Moved { what: "moved", knows_links: true, change: move_some, expected: moved.to_vec(), lost: 0 },
        Moved {
            what: "moved, and more was drawn",
            knows_links: true,
            change: |layer| {
                move_some(layer);
                for shape in [0, 2] {
                    let Shape::Path(path) = &mut layer.shapes[shape] else { panic!("not a path") };
                    path.nodes.push(Node::new(path.nodes[0].x, 250.0, NodeKind::Line));
                }
                layer.shapes.push(Shape::Component(Component::new("B", 90.0, 0.0)));
            },
            expected: vec!["stem 300 0", "stem 290 515", "snap 200 700", "corner 400 500", "guide 100 700", "stored 100 0"],
            lost: 2,
        },
        Moved {
            what: "both paths shifted, a node inserted in one and deleted in the other",
            knows_links: false,
            change: |layer| {
                for shape in [0, 2] {
                    let Shape::Path(path) = &mut layer.shapes[shape] else { panic!("not a path") };
                    path.nodes.iter_mut().for_each(|node| node.x += 10.0);
                    if shape == 0 {
                        path.nodes.insert(1, Node::new(160.0, 0.0, NodeKind::Line));
                    } else {
                        path.nodes.remove(1);
                    }
                }
            },
            expected: vec!["stem 310 0", "stem 310 500", "snap 210 700", "corner 410 500", "guide 110 700", "stored B"],
            lost: 2,
        },
    ];
    let (layer_alone, masters_alone) = (json!([{"glyph": "A", "layer": "m01"}]), json!([{"part": "masters"}]));
    let takes = [
        (false, vec![json!("all")]),
        (false, vec![layer_alone.clone()]),
        (true, vec![json!("all")]),
        (true, vec![masters_alone.clone(), layer_alone.clone()]),
        (true, vec![layer_alone, masters_alone]),
    ];
    for (nth, Moved { what, knows_links, change, expected, lost }) in cases.into_iter().enumerate() {
        for (n, (adds_guide, steps)) in takes.iter().enumerate() {
            let (dir, path, mut s) = saved(&format!("moved-{nth}-{n}"));
            changed_by_another(&path, knows_links, *adds_guide, change);
            let mut removed = 0;
            for accept in steps {
                let reply = run(&mut s, "file.reviewExternalChanges", json!({ "accept": accept }));
                removed += reply["hintUpkeep"]["removed"].as_array().map_or(0, Vec::len);
            }
            assert_eq!(held(&mut s), expected, "{what}, {steps:?}");
            // Masters taken after the drawing bring the links once more, and lose them again.
            assert!(removed >= lost && (lost > 0 || removed == 0), "{what}, {steps:?}: {removed} messages");
            run(&mut s, "path.insertNode", json!({"glyph": "A", "segment": [0, 2]}));
            assert_eq!(held(&mut s), expected, "an edit after {what}, {steps:?}");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}

/// A program that doesn't know links deleted nodes: a number it left names the node that came after, and that is not taken for it.
#[test]
fn what_was_deleted_in_the_file_is_not_the_node_that_has_its_number_there() {
    let (dir, path, mut s) = saved("deleted");
    let theirs = changed_by_another(&path, false, false, |layer| {
        for shape in [0, 2] {
            let Shape::Path(path) = &mut layer.shapes[shape] else { panic!("not a path") };
            path.nodes.remove(1);
        }
    });
    assert!(theirs.contains(&"line 200 700".to_string()), "{theirs:?}");
    run(&mut s, "file.reviewExternalChanges", json!({"accept": "all"}));
    assert_eq!(held(&mut s), without(&["line 200 0", "stored 400 0"]));
    let _ = std::fs::remove_dir_all(&dir);
}

/// What can be taken from a file by itself: the drawing of a layer, what else the layer has, the glyph's own data and the masters.
const PARTS: [&str; 4] = ["drawing", "layer", "glyph", "masters"];

/// The kinds of what names nodes and shapes ([`held`]) that come with a part.
fn kinds_with(part: &str) -> &'static [&'static str] {
    match part {
        "layer" => &["stem", "snap", "corner", "guide"],
        "glyph" => &["stored"],
        "masters" => &["global", "line"],
        _ => &[],
    }
}

/// What is done to [`letter`] in the document and in the file. A node that both still have is where it was.
fn changes() -> Vec<Vec<(&'static str, Value)>> {
    let order = |order: [usize; 3]| ("glyph.setShapeOrder", json!({"glyph": "A", "order": order}));
    let delete = |points: [[usize; 2]; 2]| ("edit.delete", json!({"glyph": "A", "points": points}));
    vec![
        vec![],
        vec![("path.insertNode", json!({"glyph": "A", "segment": [0, 1]}))],
        vec![order([2, 0, 1])],
        // Both paths behind the component one place further ahead: the numbers of the shapes change, those of the paths don't.
        vec![order([0, 2, 1])],
        vec![delete([[0, 1], [2, 3]])],
        vec![delete([[0, 3], [2, 0]])],
        // Each path has the number of the other one then, and so has each of two guides that are on the same node of theirs.
        vec![order([2, 1, 0])],
        vec![("path.makeNodeFirst", json!({"glyph": "A", "point": [2, 2]})), ("path.reverseContours", json!({"glyph": "A"}))],
    ]
}

/// [`letter`] with global guides and links of a metric line on nodes beside each other and on the same node of both paths, so that a
/// change gives one of them the numbers another one had.
fn letter_with_neighbours() -> Session {
    let mut s = letter();
    for (x, node) in [(200, [0, 2]), (100, [0, 3])] {
        let guide = run(&mut s, "guide.addGlobal", json!({"x": x, "angle": 90}))["guide"].clone();
        run(&mut s, "guide.makePowerGuide", json!({"glyph": "A", "guides": [guide], "nodes": [node]}));
    }
    s.edit("lines", |font| {
        let line = MetricLine { metric: 2, zone: false };
        let links = [(0, 1), (0, 2), (0, 3), (2, 1)].map(|(shape, node)| (line, Link::global("A", shape, node)));
        guide_data::set_line_links(&mut Arc::make_mut(&mut font.masters)[0], &links).unwrap();
        Ok(())
    })
    .unwrap();
    let mut expected: Vec<&str> = ALL[..6].to_vec();
    expected.extend(["global 200 700", "global 100 700", "line 200 0", "line 200 700", "line 100 700", "line 400 0"]);
    expected.extend(&ALL[7..]);
    assert_eq!(held(&mut s), expected);
    s
}

/// The places of the nodes of A, and the glyphs its components show: all that [`held`] can say something is on.
fn places(s: &Session) -> HashSet<String> {
    let of = |shape: &Shape| match shape {
        Shape::Path(path) => path.nodes.iter().map(|n| format!("{} {}", n.x, n.y)).collect(),
        Shape::Component(c) => vec![c.glyph.clone()],
        _ => Vec::new(),
    };
    layer(s).shapes.iter().flat_map(of).collect()
}

/// A letter as a file has it: what everything is on there, and its [`places`].
type InFile = (Vec<String>, HashSet<String>);

/// Takes `parts` of a file into the letter, by `take`, and checks what everything is on then. Whatever came with a part names what it
/// named in the file, all else what it named in the document. Where that is not in the drawing the letter has then, a stem ends at its
/// height, a stored selection is shorter, and a link is gone, with one message for each guide and each metric line. That is said here by
/// places alone, without a number. Says whether there is a step to undo: what differed in its numbers alone makes none.
fn check_taken(s: &mut Session, parts: &[&str], theirs: &InFile, what: &str, take: impl FnOnce(&mut Session) -> Value) -> bool {
    let own = held(s);
    let before = Font::clone(s.font().unwrap());
    let drawn = if parts.contains(&"drawing") { theirs.1.clone() } else { places(s) };
    let (mut expected, mut lost, mut line_lost) = (Vec::new(), 0, false);
    for kind in ["stem", "snap", "corner", "guide", "global", "line", "stored"] {
        let from = if parts.iter().any(|part| kinds_with(part).contains(&kind)) { &theirs.0 } else { &own };
        for one in from {
            let Some(place) = one.strip_prefix(kind).and_then(|rest| rest.strip_prefix(' ')) else { continue };
            if place.starts_with("at ") || drawn.contains(place) {
                expected.push(one.clone());
            } else if kind == "stem" {
                expected.push(format!("stem at {}", place.split(' ').nth(1).unwrap()));
            } else if kind == "line" {
                line_lost = true;
            } else if kind != "stored" {
                lost += 1;
            }
        }
    }
    let reply = take(s);
    let is_step = !s.font().unwrap().same_as(&before);
    let lost = if is_step { lost + usize::from(line_lost) } else { 0 };
    assert_eq!(places(s), drawn, "{what}: the drawing");
    assert_eq!(held(s), expected, "{what}");
    assert_eq!(reply["hintUpkeep"]["removed"].as_array().map_or(0, Vec::len), lost, "{what}: {reply}");
    if is_step {
        run(s, "edit.undo", json!({}));
        assert_eq!(held(s), own, "{what}, undone");
        run(s, "edit.redo", json!({}));
        assert_eq!(held(s), expected, "{what}, redone");
    }
    is_step
}

/// [`letter_with_neighbours`] with each of [`changes`] in a file of its own in `dir`, all made of the first one.
fn write_changed(dir: &std::path::Path) -> Vec<(PathBuf, InFile)> {
    let mut files: Vec<(PathBuf, InFile)> = Vec::new();
    for (n, steps) in changes().into_iter().enumerate() {
        let mut s = match files.first() {
            None => letter_with_neighbours(),
            Some((first, _)) => {
                let mut s = Session::new();
                run(&mut s, "file.open", json!({ "path": first }));
                s
            }
        };
        for (id, params) in steps {
            run(&mut s, id, params);
        }
        let path = dir.join(format!("{n}.glyphs"));
        run(&mut s, "file.saveAs", json!({ "path": path }));
        files.push((path, (held(&mut s), places(&s))));
    }
    files
}

/// The ids of the changes from the document to the file, by the one of [`PARTS`] they belong to.
fn differing(s: &mut Session, path: &std::path::Path) -> HashMap<&'static str, Vec<Value>> {
    let found = run(s, "document.compareWithFile", json!({ "path": path }));
    let mut parts: HashMap<&'static str, Vec<Value>> = HashMap::new();
    for one in found["changes"].as_array().unwrap() {
        let part = match (one["glyph"].as_str(), one["field"].as_str(), one["master"].is_string()) {
            (Some("A"), Some("outlines"), _) => "drawing",
            (Some("A"), Some("info"), true) => "layer",
            (Some("A"), Some("info"), false) => "glyph",
            (None, _, true) if one["part"] == "masters" => "masters",
            _ => continue,
        };
        parts.entry(part).or_default().push(one["id"].clone());
    }
    parts
}

/// The document and the file were changed since they were the same. Each part of the file that can be taken alone is, then each other
/// one after it, and all at once.
#[test]
fn whatever_is_taken_from_a_file_in_whichever_order_names_what_it_named() {
    let dir = folder("parts");
    let files = write_changed(&dir);
    let mut taken = HashSet::new();
    for (here, steps) in changes().into_iter().enumerate() {
        let mut s = Session::new();
        run(&mut s, "file.open", json!({ "path": files[0].0 }));
        for (id, params) in &steps {
            run(&mut s, id, params.clone());
        }
        for (there, (path, theirs)) in files.iter().enumerate().filter(|(there, _)| *there != here) {
            let take = |s: &mut Session, parts: &[&str], ids: &Value| {
                let what = format!("{parts:?} of the file with change {there} into the document with change {here}");
                check_taken(s, parts, theirs, &what, |s| run(s, "document.mergeFromFile", json!({"path": path, "take": ids})))
            };
            let undo = |s: &mut Session, is_step: bool| {
                if is_step {
                    run(s, "edit.undo", json!({}));
                }
            };
            let first = differing(&mut s, path);
            let all: Vec<&str> = PARTS.into_iter().filter(|part| first.contains_key(part)).collect();
            let is_step = take(&mut s, &all, &json!("all"));
            undo(&mut s, is_step);
            for one in all {
                taken.insert(one);
                let first_is_step = take(&mut s, &[one], &json!(first[one]));
                let then = differing(&mut s, path);
                for other in PARTS {
                    let Some(ids) = then.get(other) else { continue };
                    let is_step = take(&mut s, &[other], &json!(ids));
                    undo(&mut s, is_step);
                }
                undo(&mut s, first_is_step);
            }
        }
    }
    assert_eq!(taken.len(), PARTS.len(), "{taken:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The same for the document's own file, which a program that knows the links changed while the document was open. A layer is taken as a
/// whole there, and what the file says as it did before is not offered.
#[test]
fn whatever_another_program_changed_names_what_it_named_in_whichever_order_it_is_accepted() {
    let dir = folder("accepted");
    let files = write_changed(&dir);
    let own = dir.join("Own.glyphs");
    let orders = [vec![], vec![0, 1, 2], vec![0, 2, 1], vec![1, 0, 2], vec![1, 2, 0], vec![2, 0, 1], vec![2, 1, 0]];
    let groups: [(&[&str], Value); 3] = [
        (&["drawing", "layer"], json!({"glyph": "A", "layer": "m01"})),
        (&["glyph"], json!({"glyph": "A", "attributes": true})),
        (&["masters"], json!({"part": "masters"})),
    ];
    // Which of the groups the file changed.
    let offered = |s: &mut Session| {
        let found = run(s, "file.reviewExternalChanges", json!({}));
        let letter = found["glyphs"].as_array().unwrap().iter().find(|one| one["glyph"] == "A").cloned().unwrap_or_default();
        let has_layer = letter["layers"].as_array().is_some_and(|layers| layers.iter().any(|one| one["layer"] == "m01"));
        let has_masters = found["parts"].as_array().unwrap().iter().any(|one| one["part"] == "masters");
        [has_layer, letter["attributes"] == true, has_masters]
    };
    let mut taken = HashSet::new();
    // Every second one, since each order needs a document that has not seen the file yet.
    for (here, steps) in changes().into_iter().enumerate().step_by(2) {
        for (there, (path, theirs)) in files.iter().enumerate().skip(1).filter(|(there, _)| *there != here) {
            for order in &orders {
                std::fs::copy(&files[0].0, &own).unwrap();
                let mut s = Session::new();
                run(&mut s, "file.open", json!({ "path": own }));
                for (id, params) in &steps {
                    run(&mut s, id, params.clone());
                }
                std::fs::copy(path, &own).unwrap();
                let what = |parts: &[&str]| format!("{parts:?} in the order {order:?}, change {there} in the file and {here} in the document");
                if order.is_empty() {
                    let parts: Vec<&str> =
                        groups.iter().zip(offered(&mut s)).filter(|(_, is_there)| *is_there).flat_map(|((parts, _), _)| parts.to_vec()).collect();
                    check_taken(&mut s, &parts, theirs, &what(&parts), |s| run(s, "file.reviewExternalChanges", json!({"accept": "all"})));
                }
                for group in order {
                    if !offered(&mut s)[*group] {
                        continue;
                    }
                    taken.insert(*group);
                    let (parts, accept) = &groups[*group];
                    check_taken(&mut s, parts, theirs, &what(parts), |s| run(s, "file.reviewExternalChanges", json!({"accept": [accept]})));
                }
            }
        }
    }
    assert_eq!(taken.len(), groups.len(), "{taken:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The paths have another order here than in the file, so that a stem and a global guide the file doesn't know have the numbers there
/// that those of the file have. They stay on their own path, and are not taken for the others where that path is drawn otherwise.
#[test]
fn what_has_the_numbers_of_something_in_the_file_is_not_taken_for_it() {
    let dir = folder("numbers");
    let global = |s: &mut Session, x: f64| {
        let guide = run(s, "guide.addGlobal", json!({"x": x, "angle": 90}))["guide"].clone();
        run(s, "guide.makePowerGuide", json!({"glyph": "A", "guides": [guide], "nodes": [[0, 3]]}));
    };
    for drawn_otherwise in [false, true] {
        let path = dir.join(format!("{drawn_otherwise}.glyphs"));
        let mut s = Session::with_document();
        s.edit("setup", |font| {
            let mut g = font.glyph_mut("A")?;
            let layer = g.layer_mut("m01").unwrap();
            layer.shapes = vec![Shape::Path(Path::rect(100.0, 0.0, 200.0, 700.0)), Shape::Path(Path::rect(300.0, 0.0, 400.0, 500.0))];
            set_ps_hints(layer, &[PsHint::stem(true, node(0, 0), node(0, 3))]).unwrap();
            Ok(())
        })
        .unwrap();
        global(&mut s, 100.0);
        run(&mut s, "file.saveAs", json!({ "path": path }));

        run(&mut s, "glyph.setShapeOrder", json!({"glyph": "A", "order": [1, 0]}));
        s.edit("a stem more", |font| {
            let mut g = font.glyph_mut("A")?;
            let layer = g.layer_mut("m01").unwrap();
            if let Shape::Path(path) = &mut layer.shapes[0]
                && drawn_otherwise
            {
                path.nodes.iter_mut().for_each(|node| (node.x, node.y) = (node.x + 7.0, node.y + 30.0));
                path.nodes.push(Node::new(307.0, 250.0, NodeKind::Line));
            }
            let hint = PsHint::stem(true, node(0, 0), node(0, 3)).to_hint(layer.info.hints[0].family, &NodeOrder::of(layer));
            layer.info.hints.push(hint);
            Ok(())
        })
        .unwrap();
        global(&mut s, 300.0);
        let (x, bottom, top) = if drawn_otherwise { (307, 30, 530) } else { (300, 0, 500) };
        let stems = ["stem 100 0".to_string(), "stem 100 700".into(), format!("stem {x} {bottom}"), format!("stem {x} {top}")];
        let own: Vec<String> = stems.iter().cloned().chain(["global 100 700".to_string(), format!("global {x} {top}")]).collect();
        assert_eq!(held(&mut s), own);

        let parts = differing(&mut s, &path);
        let after_drawing = if drawn_otherwise {
            ["stem 100 0", "stem 100 700", "stem at 30", "stem at 530", "global 100 700"].map(String::from).to_vec()
        } else {
            own.clone()
        };
        // The masters of the file bring its one guide, whose path is the second one here.
        let after_masters: Vec<String> = stems.iter().cloned().chain(["global 100 700".to_string()]).collect();
        for (part, expected) in [("drawing", after_drawing), ("masters", after_masters)] {
            run(&mut s, "document.mergeFromFile", json!({"path": path, "take": parts[part]}));
            assert_eq!(held(&mut s), expected, "{part}, drawn otherwise: {drawn_otherwise}");
            run(&mut s, "edit.undo", json!({}));
            assert_eq!(held(&mut s), own);
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The master's name comes from the file and its guides don't: they are still those of the document, with its numbers.
#[test]
fn a_name_taken_for_a_master_leaves_its_guides_alone() {
    let (dir, path, mut s) = saved("name");
    let mut other = Session::new();
    run(&mut other, "file.open", json!({ "path": path }));
    other
        .edit("name", |font| {
            Arc::make_mut(&mut font.masters)[0].name = "Another".into();
            Ok(())
        })
        .unwrap();
    run(&mut other, "file.save", json!({}));
    change(&mut s);
    let found = run(&mut s, "document.compareWithFile", json!({ "path": path }));
    let names = found["changes"].as_array().unwrap().iter().filter(|one| one["part"] == "masters" && one["field"] == "name");
    let ids: Vec<Value> = names.map(|one| one["id"].clone()).collect();
    assert_eq!(ids.len(), 1, "{found}");
    run(&mut s, "document.mergeFromFile", json!({"path": path, "take": ids}));
    assert_eq!(s.font().unwrap().masters[0].name, "Another");
    assert_eq!(held(&mut s), ALL);
    run(&mut s, "path.insertNode", json!({"glyph": "A", "segment": [1, 1]}));
    run(&mut s, "glyph.setShapeOrder", json!({"glyph": "A", "order": [2, 0, 1]}));
    assert_eq!(held(&mut s), ALL, "edits after it");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Some dozens of edits that keep every named node, in any order: all stays on its node, and so it does all the way back and forth.
#[test]
fn many_edits_and_their_undo_keep_everything_on_its_node() {
    const EDITS: usize = 60;
    let mut s = letter();
    let mut seed = 7_u64;
    let mut any = move |below: usize| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        usize::try_from((seed >> 33) % u64::try_from(below).unwrap()).unwrap()
    };
    let mut done = Vec::new();
    while done.len() < EDITS {
        let l = layer(&s);
        let paths: Vec<(usize, usize)> =
            l.shapes.iter().enumerate().filter_map(|(i, shape)| if let Shape::Path(p) = shape { Some((i, p.nodes.len())) } else { None }).collect();
        let (shape, nodes) = paths[any(paths.len())];
        let (id, params) = match any(4) {
            0 => ("path.insertNode", json!({"glyph": "A", "segment": [shape, any(nodes)], "t": 0.3})),
            1 => ("path.makeNodeFirst", json!({"glyph": "A", "point": [shape, 1 + any(nodes - 1)]})),
            2 => ("path.reverseContours", json!({"glyph": "A", "shapes": [shape]})),
            _ => {
                let order = [[1, 2, 0], [2, 0, 1], [1, 0, 2]][any(3)];
                ("glyph.setShapeOrder", json!({"glyph": "A", "order": order}))
            }
        };
        done.push(id);
        run(&mut s, id, params);
        assert_eq!(held(&mut s), ALL, "{done:?}");
    }
    for way in ["edit.undo", "edit.redo"] {
        for _ in 0..EDITS {
            run(&mut s, way, json!({}));
            assert_eq!(held(&mut s), ALL, "{way}");
        }
    }
}

/// What names nodes from outside of the drawing finds them again in one that takes its place: the nodes of the backup are listed in
/// another order, and have numbers of their own.
#[test]
fn a_backup_used_as_master_keeps_what_names_its_nodes_from_outside() {
    let mut s = letter();
    s.edit("a backup", |font| {
        let mut g = font.glyph_mut("A")?;
        let mut backup = g.layer_mut("m01").unwrap().clone();
        backup.id = "kept".into();
        backup.shapes.rotate_left(1);
        backup.info.hints = Vec::new();
        backup.info.guides = Vec::new();
        g.layers.push(backup);
        Ok(())
    })
    .unwrap();
    let outside = without(&["stem 300 0", "stem 300 500", "snap 200 700", "corner 400 500", "guide 100 700"]);
    run(&mut s, "layers.useAsMaster", json!({"glyphs": ["A"], "layer": "kept"}));
    let mut found = held(&mut s);
    found.sort();
    let mut expected = outside;
    expected.sort_unstable();
    assert_eq!(found, expected);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(held(&mut s), ALL);
}

/// The stored selections of a pasted glyph are of the drawing they come with, also where the glyph had one that says the same.
#[test]
fn a_glyph_pasted_whole_brings_its_stored_selections() {
    let mut s = letter();
    let copied = run(&mut s, "edit.copy", json!({"glyphs": ["A"]}))["json"].clone();
    run(&mut s, "glyph.setShapeOrder", json!({"glyph": "A", "order": [2, 1, 0]}));
    run(&mut s, "edit.storeSelection", json!({"glyph": "A", "name": "feet", "points": [[0, 0], [2, 1]], "shapes": [1]}));
    run(&mut s, "edit.pasteSpecial", json!({"mode": "sameName", "json": copied}));
    let stored = |all: Vec<String>| all.into_iter().filter(|one| one.starts_with("stored")).collect::<Vec<_>>();
    assert_eq!(stored(held(&mut s)), ["stored 100 0", "stored 400 0", "stored B"]);
}
