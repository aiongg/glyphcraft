//! Corner component commands (M6.9): `cornerComponent.add` on nodes and extra nodes,
//! `setGlyph`, `setScale` (mirroring included), `setAlignment`, and Copy and Paste of corners
//! onto other nodes, with their refusals.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_geom::Vec2;
use glyphcraft_model::attach::{Attachment, CapHint, SegmentHint, attachment};
use glyphcraft_model::corner::{CornerAlignment, CornerHint, CornerTarget, corner_hint, insert_corners};
use glyphcraft_model::{Font, Node, NodeKind, Path, Shape};
use glyphcraft_testkit::snapshot;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn run_err(s: &mut Session, id: &str, p: Value) -> String {
    let before = snapshot(s);
    let e = s.execute(id, &p).err().unwrap_or_else(|| panic!("{id} {p} succeeded")).to_string();
    assert_eq!(snapshot(s), before, "{id} {p} failed but changed the session");
    e
}

fn path(closed: bool, nodes: &[(f64, f64, NodeKind)]) -> Shape {
    Shape::Path(Path::new(closed, nodes.iter().map(|&(x, y, k)| Node::new(x, y, k)).collect()))
}

fn lines(closed: bool, points: &[(f64, f64)]) -> Shape {
    path(closed, &points.iter().map(|&(x, y)| (x, y, NodeKind::Line)).collect::<Vec<_>>())
}

/// Two corner glyphs, `I` (a rectangle, an open path and a path with a curve) and `T` (two
/// crossing rectangles), in the model's node order.
fn session() -> Session {
    let mut font = Font::new("Corners");
    let glyphs: [(&str, Vec<Shape>); 5] = [
        ("_corner.one", vec![lines(false, &[(0.0, 50.0), (-50.0, 50.0), (-50.0, 0.0), (25.0, 0.0)])]),
        ("_corner.two", vec![lines(false, &[(0.0, 30.0), (-30.0, 30.0), (-30.0, 0.0), (15.0, 0.0)])]),
        ("notACorner", vec![lines(true, &[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0)])]),
        (
            "I",
            vec![
                lines(true, &[(100.0, 0.0), (400.0, 0.0), (400.0, 500.0), (100.0, 500.0)]),
                lines(false, &[(500.0, 0.0), (500.0, 100.0), (600.0, 100.0)]),
                path(
                    true,
                    &[
                        (0.0, 600.0, NodeKind::Line),
                        (50.0, 650.0, NodeKind::OffCurve),
                        (100.0, 650.0, NodeKind::OffCurve),
                        (150.0, 600.0, NodeKind::Curve),
                    ],
                ),
            ],
        ),
        (
            "T",
            vec![
                lines(true, &[(0.0, 400.0), (500.0, 400.0), (500.0, 500.0), (0.0, 500.0)]),
                lines(true, &[(200.0, 0.0), (300.0, 0.0), (300.0, 600.0), (200.0, 600.0)]),
            ],
        ),
    ];
    for (name, shapes) in glyphs {
        // `I` and `T` come with the new font.
        if font.glyph(name).is_none() {
            font.add_glyph(name, Vec::new(), 600.0).unwrap();
        }
        font.glyph_mut(name).unwrap().layer_mut("m01").unwrap().shapes = shapes;
    }
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    s
}

fn corners(s: &Session, glyph: &str) -> Vec<CornerHint> {
    let layer = s.font().unwrap().glyph(glyph).unwrap().layer("m01").unwrap();
    layer.info.hints.iter().map(|h| corner_hint(h).unwrap().unwrap()).collect()
}

fn keys(s: &Session, glyph: &str, hint: usize) -> Vec<String> {
    let layer = s.font().unwrap().glyph(glyph).unwrap().layer("m01").unwrap();
    layer.info.hints[hint].value.as_dict().unwrap().entries.iter().map(|(k, _)| k.as_str().to_string()).collect()
}

fn undo_steps(s: &Session) -> usize {
    s.doc().unwrap().history.undo.len()
}

/// The corner sits on the selected node, counted in the file's order, and the outline has it
/// fitted; a second corner on the same node takes its place.
#[test]
fn corner_component_add_attaches_a_corner_to_each_node() {
    let mut s = session();
    let r = run(&mut s, "cornerComponent.add", json!({"glyph": "I", "points": [[0, 0]], "corner": "_corner.one"}));
    assert_eq!((r["corners"].clone(), r["added"].clone(), r["replaced"].clone()), (json!([0]), json!(1), json!(0)));
    assert_eq!(r["selection"], json!({"glyph": "I", "layer": "m01", "corners": [0]}));
    assert!(r.get("warning").is_none(), "{r}");
    // Model node 0 of a closed path is the file's last node.
    assert_eq!(corners(&s, "I"), [CornerHint::new("_corner.one", 0, 3)]);
    assert_eq!(undo_steps(&s), 1);

    let font = s.font().unwrap();
    let fitted = insert_corners(font, font.glyph("I").unwrap().layer("m01").unwrap()).unwrap().unwrap();
    let Shape::Path(host) = &fitted[0] else { panic!() };
    let points: Vec<(f64, f64)> = host.nodes.iter().map(|n| (n.x, n.y)).collect();
    assert_eq!(points.len(), 7, "{points:?}");
    for p in [(100.0, 50.0), (50.0, 50.0), (50.0, 0.0), (125.0, 0.0)] {
        assert!(points.contains(&p), "{p:?} in {points:?}");
    }

    // Two nodes at once; node 0 already holds a corner, which is replaced in place.
    let r = run(&mut s, "cornerComponent.add", json!({"glyph": "I", "points": [[0, 0], [0, 2]], "corner": "_corner.two"}));
    assert_eq!((r["corners"].clone(), r["added"].clone(), r["replaced"].clone()), (json!([0, 1]), json!(1), json!(1)));
    assert_eq!(corners(&s, "I"), [CornerHint::new("_corner.two", 0, 3), CornerHint::new("_corner.two", 0, 1)]);
    assert_eq!(undo_steps(&s), 2);
}

/// An extra node is named by its position: the two segments crossing there are stored, the
/// earlier path first.
#[test]
fn corner_component_add_attaches_a_corner_to_an_extra_node() {
    let mut s = session();
    let r = run(&mut s, "cornerComponent.add", json!({"glyph": "T", "extraNodes": [[200, 400]], "corner": "_corner.one"}));
    assert_eq!(r["corners"], json!([0]));
    let mut want = CornerHint::new("_corner.one", 0, 0);
    // The bottom edge of path 0 ends at its model node 1 (file node 0); the left edge of path 1
    // ends at its model node 0 (file node 3).
    want.target = CornerTarget::Intersection { shape: 0, node: 0, other_shape: 1, other_node: 3 };
    assert_eq!(corners(&s, "T"), [want]);

    let e = run_err(&mut s, "cornerComponent.add", json!({"glyph": "T", "extraNodes": [[100, 100]], "corner": "_corner.one"}));
    assert!(e.contains("no two segments"), "{e}");
    // A regular node is not an extra node.
    let e = run_err(&mut s, "cornerComponent.add", json!({"glyph": "T", "extraNodes": [[0, 400]], "corner": "_corner.one"}));
    assert!(e.contains("no two segments"), "{e}");
}

/// Decomposing a corner on an extra node joins the two paths there and keeps the layer's other corners: one on another
/// extra node of the paths lands on the node the join made.
#[test]
fn decomposing_a_corner_on_an_extra_node_joins_its_paths() {
    let mut s = session();
    run(&mut s, "cornerComponent.add", json!({"glyph": "T", "extraNodes": [[200, 400]], "corner": "_corner.one"}));
    let paths = |s: &Session| s.font().unwrap().glyph("T").unwrap().layers[0].shapes.len();
    let before = paths(&s);
    run(&mut s, "cornerComponent.decompose", json!({"glyph": "T", "corners": [0]}));
    assert!(corners(&s, "T").is_empty());
    assert_eq!(paths(&s), before - 1, "the two paths are one");
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(paths(&s), before);
    assert_eq!(corners(&s, "T").len(), 1);
}

/// Replacing the glyph keeps the node, the scale and the alignment, and every other stored key.
#[test]
fn corner_component_set_glyph_keeps_node_scale_and_alignment() {
    let mut s = session();
    run(&mut s, "cornerComponent.add", json!({"glyph": "I", "points": [[0, 1]], "corner": "_corner.one"}));
    run(&mut s, "cornerComponent.setScale", json!({"glyph": "I", "corners": [0], "scaleX": 150, "scaleY": 80}));
    run(&mut s, "cornerComponent.setAlignment", json!({"glyph": "I", "corners": [0], "mode": "both"}));
    let r = run(&mut s, "cornerComponent.setGlyph", json!({"glyph": "I", "corners": [0], "corner": "_corner.two"}));
    assert_eq!(r["selection"], json!({"glyph": "I", "layer": "m01", "corners": [0]}));
    let mut want = CornerHint::new("_corner.two", 0, 0);
    want.scale = Vec2::new(1.5, 0.8);
    want.alignment = CornerAlignment::Both;
    assert_eq!(corners(&s, "I"), [want]);
    assert_eq!(keys(&s, "I", 0), ["name", "options", "origin", "scale", "type"]);

    for (params, why) in [
        (json!({"glyph": "I", "corners": [0], "corner": "notACorner"}), "not a corner glyph"),
        (json!({"glyph": "I", "corners": [3], "corner": "_corner.one"}), "does not resolve"),
        (json!({"glyph": "I", "corners": [], "corner": "_corner.one"}), "must not be empty"),
    ] {
        let e = run_err(&mut s, "cornerComponent.setGlyph", params.clone());
        assert!(e.contains(why), "{params}: {e}");
    }
}

/// A negative scale mirrors the corner; `flip`, the Palette's mirror buttons, negates the scale
/// of each corner on its axis, so mirroring twice gives the stored hint back.
#[test]
fn corner_component_set_scale_and_mirroring() {
    let mut s = session();
    run(&mut s, "cornerComponent.add", json!({"glyph": "I", "points": [[0, 0], [0, 1]], "corner": "_corner.one"}));
    run(&mut s, "cornerComponent.setScale", json!({"glyph": "I", "corners": [0], "scaleX": -100}));
    let c = corners(&s, "I");
    assert_eq!((c[0].scale, c[1].scale), (Vec2::new(-1.0, 1.0), Vec2::new(1.0, 1.0)));
    assert!(c[0].is_flipped());

    run(&mut s, "cornerComponent.setScale", json!({"glyph": "I", "corners": [0, 1], "flip": "horizontal"}));
    let c = corners(&s, "I");
    assert_eq!((c[0].scale, c[1].scale), (Vec2::new(1.0, 1.0), Vec2::new(-1.0, 1.0)));
    // An unscaled corner is written without `scale`.
    assert_eq!(keys(&s, "I", 0), ["name", "origin", "type"]);
    run(&mut s, "cornerComponent.setScale", json!({"glyph": "I", "corners": [1], "flip": "vertical"}));
    assert_eq!(corners(&s, "I")[1].scale, Vec2::new(-1.0, -1.0));
    // The Palette's mirror commands flip selected corners the same way.
    run(&mut s, "transform.mirrorHorizontal", json!({"glyph": "I", "corners": [1]}));
    assert_eq!(&*s.doc().unwrap().history.undo.last().unwrap().label, "Mirror Horizontally");
    run(&mut s, "transform.mirrorVertical", json!({"glyph": "I", "corners": [1]}));
    assert_eq!(&*s.doc().unwrap().history.undo.last().unwrap().label, "Mirror Vertically");
    assert_eq!(corners(&s, "I")[1].scale, Vec2::new(1.0, 1.0));
    assert_eq!(undo_steps(&s), 6);
    // Transform Again would mirror the whole layer: a flip in place is nothing it repeats.
    run_err(&mut s, "transform.again", json!({"glyph": "I"}));
    // Corners flip in place: other targets and an origin are refused, not dropped.
    for extra in [json!({"side": "background"}), json!({"shapes": [0]}), json!({"origin": [0, 0]})] {
        let mut params = json!({"glyph": "I", "corners": [1]});
        params.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        let e = run_err(&mut s, "transform.mirrorHorizontal", params.clone());
        assert!(e.contains("is not taken"), "{params}: {e}");
    }
    assert_eq!(undo_steps(&s), 6);

    for (params, why) in [
        (json!({"glyph": "I", "corners": [0], "scaleX": 0}), "must not be 0"),
        (json!({"glyph": "I", "corners": [0], "scaleY": 20000}), "must not be 0"),
        (json!({"glyph": "I", "corners": [0]}), "give `scaleX`"),
        (json!({"glyph": "I", "corners": [0], "flip": "diagonal"}), "`flip`"),
    ] {
        let e = run_err(&mut s, "cornerComponent.setScale", params.clone());
        assert!(e.contains(why), "{params}: {e}");
    }
}

#[test]
fn corner_component_set_alignment_writes_the_stored_options() {
    let mut s = session();
    run(&mut s, "cornerComponent.add", json!({"glyph": "I", "points": [[0, 0]], "corner": "_corner.one"}));
    for (mode, want) in
        [("right", CornerAlignment::Right), ("none", CornerAlignment::Unaligned), ("both", CornerAlignment::Both), ("left", CornerAlignment::Left)]
    {
        run(&mut s, "cornerComponent.setAlignment", json!({"glyph": "I", "corners": [0], "mode": mode}));
        assert_eq!(corners(&s, "I")[0].alignment, want, "{mode}");
    }
    // Left is the default and is written without `options`.
    assert_eq!(keys(&s, "I", 0), ["name", "origin", "type"]);
    let e = run_err(&mut s, "cornerComponent.setAlignment", json!({"glyph": "I", "corners": [0], "mode": "unused"}));
    assert!(e.contains("`mode`"), "{e}");
}

/// A copied corner pastes onto every selected node with its size, mirrored where the level edge lies on its other side; several copied
/// corners paste onto as many nodes; any other selection is refused and changes nothing.
#[test]
fn corner_copy_paste_onto_nodes() {
    let mut s = session();
    run(&mut s, "cornerComponent.add", json!({"glyph": "I", "points": [[0, 0]], "corner": "_corner.one"}));
    run(&mut s, "cornerComponent.setScale", json!({"glyph": "I", "corners": [0], "scaleX": -100}));
    run(&mut s, "cornerComponent.setAlignment", json!({"glyph": "I", "corners": [0], "mode": "right"}));
    let copied = run(&mut s, "edit.copy", json!({"glyph": "I", "corners": [0]}));
    assert_eq!(copied["corners"], 1);
    let text = copied["json"].as_str().unwrap().to_string();

    let r = run(&mut s, "edit.paste", json!({"glyph": "I", "json": text, "points": [[0, 1], [0, 2]]}));
    assert_eq!((r["pasted"].clone(), r["flavour"].clone(), r["corners"].clone()), (json!(2), json!("corners"), json!([1, 2])));
    let c = corners(&s, "I");
    assert_eq!(c.len(), 3);
    // It sat on a left foot. Node 1 is the right foot, node 2 the right head, which is a left foot turned by half a turn.
    for (k, node, x, alignment) in [(1, 0, 1.0, CornerAlignment::Left), (2, 1, -1.0, CornerAlignment::Right)] {
        assert_eq!(c[k].target, CornerTarget::Node { shape: 0, node });
        assert_eq!((c[k].name.as_str(), c[k].scale, c[k].alignment), ("_corner.one", Vec2::new(x, 1.0), alignment));
    }

    // Into another glyph through `text`, two corners onto two nodes in order.
    run(&mut s, "cornerComponent.setGlyph", json!({"glyph": "I", "corners": [1], "corner": "_corner.two"}));
    let two = run(&mut s, "edit.copy", json!({"glyph": "I", "corners": [0, 1]}))["json"].as_str().unwrap().to_string();
    run(&mut s, "edit.paste", json!({"glyph": "T", "text": two, "points": [[1, 0], [1, 1]]}));
    let names: Vec<String> = corners(&s, "T").into_iter().map(|c| c.name).collect();
    assert_eq!(names, ["_corner.one", "_corner.two"]);

    for (params, why) in [
        (json!({"glyph": "I", "json": text}), "select the nodes"),
        (json!({"glyph": "I", "json": text, "shapes": [0]}), "paste onto nodes"),
        (json!({"glyph": "I", "json": text, "points": [[1, 0]]}), "ends an open path"),
        (json!({"glyph": "I", "json": two, "points": [[0, 3]]}), "select one node for each"),
        (json!({"glyph": "_corner.one", "json": text, "points": [[0, 1]]}), "itself"),
    ] {
        let e = run_err(&mut s, "edit.paste", params.clone());
        assert!(e.contains(why), "{params}: {e}");
    }
    let e = run_err(&mut s, "edit.copy", json!({"glyph": "T", "corners": [5]}));
    assert!(e.contains("does not resolve"), "{e}");
    // A cut of corners is refused rather than taking the whole layer.
    let e = run_err(&mut s, "edit.cut", json!({"glyph": "T", "corners": [0]}));
    assert!(e.contains("cannot be cut"), "{e}");
}

/// `edit.delete` with `hints` removes those corner components in one undo step and leaves the
/// outline's nodes alone; a hint the layer lacks, or `hints` on the background, changes nothing.
#[test]
fn edit_delete_removes_selected_corners() {
    let mut s = session();
    run(&mut s, "cornerComponent.add", json!({"glyph": "I", "points": [[0, 0], [0, 1], [0, 2]], "corner": "_corner.one"}));
    let shapes = s.font().unwrap().glyph("I").unwrap().layer("m01").unwrap().shapes.clone();
    let steps = undo_steps(&s);
    run(&mut s, "edit.delete", json!({"glyph": "I", "hints": [0, 2]}));
    assert_eq!(undo_steps(&s), steps + 1, "one undo step");
    assert_eq!(corners(&s, "I"), [CornerHint::new("_corner.one", 0, 0)]);
    assert_eq!(s.font().unwrap().glyph("I").unwrap().layer("m01").unwrap().shapes, shapes, "the paths stay");
    let e = run_err(&mut s, "edit.delete", json!({"glyph": "I", "hints": [4]}));
    assert!(e.contains("does not resolve"), "{e}");
    let e = run_err(&mut s, "edit.delete", json!({"glyph": "I", "side": "background", "hints": [0]}));
    assert!(e.contains("foreground"), "{e}");
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(corners(&s, "I").len(), 3);
}

/// Option-drag (`selection.move` with `duplicate`) copies the attachments of what it copies. Nodes of a hint count in
/// file order: on the closed rectangle the file's node k is the model's node k + 1.
#[test]
fn a_duplicate_keeps_the_attachments_whose_nodes_are_copied() {
    let mut s = session();
    s.edit("hints", |font| {
        let mut g = font.glyph_mut("I")?;
        let hints = &mut g.layers.first_mut().unwrap().info.hints;
        hints.push(CornerHint::new("_corner.one", 0, 0).to_hint());
        hints.push(CornerHint::new("_corner.two", 0, 2).to_hint());
        hints.push(CapHint::new("_cap.round", 0, 3).to_hint());
        hints.push(Attachment::Segment(SegmentHint::new("_segment.wave", 0, 1)).to_hint());
        hints.push(Attachment::Brush(SegmentHint::new("_brush.dry", 0, 3)).to_hint());
        Ok(())
    })
    .unwrap();
    let origins = |s: &Session| -> Vec<(String, usize, usize)> {
        s.font().unwrap().glyph("I").unwrap().layers[0]
            .info
            .hints
            .iter()
            .map(|h| match (corner_hint(h).unwrap(), attachment(h).unwrap()) {
                (Some(c), _) => match c.target {
                    CornerTarget::Node { shape, node } => (c.name, shape, node),
                    other => panic!("{other:?}"),
                },
                (None, Some(a)) => (a.name().to_string(), a.origin().0, a.origin().1),
                (None, None) => panic!("{h:?}"),
            })
            .collect()
    };
    let before = origins(&s);
    let at = |name: &str, shape: usize, node: usize| (name.to_string(), shape, node);

    // The whole rectangle: every attachment, on the same nodes of the copy.
    let all = json!([[0, 0], [0, 1], [0, 2], [0, 3]]);
    run(&mut s, "selection.move", json!({"glyph": "I", "points": all, "dx": 500, "dy": 0, "duplicate": true}));
    let copied: Vec<_> = before.iter().map(|(n, _, node)| at(n, 3, *node)).collect();
    assert_eq!(origins(&s), [before.clone(), copied].concat());
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(origins(&s), before);

    // Two of its segments, as an open path of three nodes: the corner between them, the cap that starts on the first
    // and the segment component that ends on the last.
    run(&mut s, "selection.move", json!({"glyph": "I", "points": [[0, 0], [0, 1], [0, 2]], "dx": 500, "dy": 0, "duplicate": true}));
    let copied = vec![at("_corner.one", 3, 1), at("_cap.round", 3, 0), at("_segment.wave", 3, 2)];
    assert_eq!(origins(&s), [before, copied].concat());
}

/// A corner whose glyph has a path of one node leaves the other fitted, and the layer's display,
/// the setter's warning and Decompose of a component that uses the glyph each name it.
#[test]
fn one_bad_corner_is_named_and_the_other_stays_fitted() {
    let mut s = session();
    s.edit("fixture", |f| {
        let host = lines(true, &[(100.0, 0.0), (400.0, 0.0), (400.0, 250.0), (400.0, 500.0), (100.0, 500.0)]);
        f.glyph_mut("_corner.two").unwrap().layer_mut("m01").unwrap().shapes = vec![lines(false, &[(0.0, 30.0)])];
        f.glyph_mut("I").unwrap().layer_mut("m01").unwrap().shapes = vec![host];
        f.glyph_mut("H").unwrap().layer_mut("m01").unwrap().shapes = vec![Shape::Component(glyphcraft_model::Component::new("I", 0.0, 0.0))];
        Ok(())
    })
    .unwrap();
    run(&mut s, "cornerComponent.add", json!({"glyph": "I", "points": [[0, 0]], "corner": "_corner.one"}));
    let r = run(&mut s, "cornerComponent.add", json!({"glyph": "I", "points": [[0, 2]], "corner": "_corner.two"}));
    assert!(r["warning"].as_str().unwrap().contains("_corner.two"), "{r}");

    let shown = run(&mut s, "layer.display", json!({"glyph": "I"}));
    let unfitted = shown["unfitted"].as_array().unwrap();
    assert_eq!(unfitted.len(), 1, "{shown}");
    assert_eq!((unfitted[0]["hint"].clone(), unfitted[0]["glyph"].clone()), (json!(1), json!("_corner.two")), "{shown}");
    let font = s.font().unwrap();
    assert!(font.outline("I", "m01").unwrap().elements().len() > 6, "the good corner is drawn");

    let r = run(&mut s, "glyph.decomposeGlyph", json!({"glyph": "H"}));
    let warnings = r["warnings"].to_string();
    assert!(warnings.contains("_corner.two") && !warnings.contains("_corner.one"), "{r}");
    let layer = s.font().unwrap().glyph("H").unwrap().layer("m01").unwrap();
    let Shape::Path(p) = &layer.shapes[0] else { panic!("{:?}", layer.shapes) };
    assert_eq!(p.nodes.len(), 8, "the five nodes and the three of the good corner");
}

/// A file may store the two segments of a crossing in either order: it is one extra node.
#[test]
fn a_corner_on_a_crossing_stored_the_other_way_round_is_replaced() {
    let mut s = session();
    let mut stored = CornerHint::new("_corner.one", 0, 0);
    stored.target = CornerTarget::Intersection { shape: 1, node: 3, other_shape: 0, other_node: 0 };
    s.edit("stored", |f| {
        let mut g = f.glyph_mut("T")?;
        g.layer_mut("m01").unwrap().info.hints = vec![stored.to_hint()];
        Ok(())
    })
    .unwrap();
    let r = run(&mut s, "cornerComponent.add", json!({"glyph": "T", "extraNodes": [[200, 400]], "corner": "_corner.two"}));
    assert_eq!((r["added"].as_u64(), r["replaced"].as_u64()), (Some(0), Some(1)), "{r}");
    let found = corners(&s, "T");
    assert_eq!(found.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["_corner.two"]);
}

/// The sides at (100, 0) of `I` are 500 up and 300 across.
#[test]
fn a_corner_that_reaches_past_a_side_is_refused() {
    let mut s = session();
    run(&mut s, "cornerComponent.add", json!({"glyph": "I", "points": [[0, 0]], "corner": "_corner.one"}));
    for scale in [json!({"scaleY": 1100}), json!({"scaleX": 1300})] {
        let mut params = json!({"glyph": "I", "corners": [0]});
        params.as_object_mut().unwrap().extend(scale.as_object().unwrap().clone());
        let e = run_err(&mut s, "cornerComponent.setScale", params);
        assert!(e.contains("too large"), "{e}");
    }
    // 275 across fits alone, but not beside the 50 that the corner at the other end takes of the same side.
    run(&mut s, "cornerComponent.setScale", json!({"glyph": "I", "corners": [0], "scaleX": 1100}));
    let e = run_err(&mut s, "cornerComponent.add", json!({"glyph": "I", "points": [[0, 1]], "corner": "_corner.one"}));
    assert!(e.contains("too large"), "{e}");
}

/// A pasted corner goes onto the same nodes of every master when the batch asks for it, one undo step, and a master that is built
/// differently is named and stays as it is.
#[test]
fn a_pasted_corner_reaches_every_master_that_has_the_nodes() {
    let mut s = session();
    run(&mut s, "font.master.add", json!({"name": "Bold"}));
    run(&mut s, "font.master.add", json!({"name": "Black"}));
    let ids: Vec<String> = s.font().unwrap().masters.iter().map(|m| m.id.clone()).collect();
    run(&mut s, "cornerComponent.add", json!({"glyph": "I", "points": [[0, 0]], "corner": "_corner.one", "mirrored": "auto"}));
    let shapes: Vec<Shape> = s.font().unwrap().glyph("I").unwrap().layer("m01").unwrap().shapes.to_vec();
    s.edit("Test", |font| {
        let mut glyph = font.glyph_mut("I")?;
        for id in &ids[1..] {
            let layer = glyph.layers.iter_mut().find(|l| l.id == *id).unwrap();
            layer.shapes = shapes.clone();
            layer.info.hints.clear();
        }
        glyph.layers.iter_mut().find(|l| l.id == ids[2]).unwrap().shapes.truncate(1);
        Ok(())
    })
    .unwrap();
    let text = run(&mut s, "edit.copy", json!({"glyph": "I", "corners": [0]}))["json"].as_str().unwrap().to_string();
    let steps = undo_steps(&s);
    let step = json!({"command": "edit.paste", "params": {"glyph": "I", "layer": "m01", "json": text, "points": [[0, 1]]}});
    let r = run(&mut s, "command.batch", json!({"label": "Paste", "steps": [step], "everyMaster": true}));
    assert_eq!(undo_steps(&s), steps + 1, "{r}");
    let on = |s: &Session, id: &str| -> Vec<CornerHint> {
        let layer = s.font().unwrap().glyph("I").unwrap().layer(id).unwrap();
        layer.info.hints.iter().map(|h| corner_hint(h).unwrap().unwrap()).collect()
    };
    // Node 1 is the right foot, the file's node 0.
    let mirrored = CornerHint { scale: Vec2::new(-1.0, 1.0), alignment: CornerAlignment::Right, ..CornerHint::new("_corner.one", 0, 0) };
    assert_eq!(on(&s, "m01")[1], mirrored);
    assert_eq!(on(&s, &ids[1]), [mirrored]);
    assert!(on(&s, &ids[2]).is_empty());
    assert_eq!(r["skipped"][0]["layer"], json!(ids[2]), "{r}");
}
