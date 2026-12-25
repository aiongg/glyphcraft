//! The transformations and the numbers of Properties on every weight (`matchLayers`), what is added to a drawing on every
//! weight that matched it (`matchAdded`), and transformations of parts that automatic alignment places: each is about the chosen point of the part's own box, and what stands there stays there.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_model::{Alignment, Anchor, Axis, Component, Font, Glyph, GlyphTable, Layer, Master, Node, NodeKind, Path, PerAxis, Shape};
use serde_json::{Value, json};

const WEIGHTS: [(&str, f64); 2] = [("light", 300.0), ("bold", 340.0)];

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// Light and Bold; `base` a box as wide as its weight says, with a place for a mark, and `mark`; `alone` made of the base,
/// `beside` of two of them, `held` of the base with the mark on it, each placed by alignment.
fn session() -> Session {
    let mut f = Font::new("Weights");
    f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
    let master = |id: &str, w: f64| Master { id: id.into(), name: id.to_uppercase(), location: PerAxis::as_read(vec![w]), ..Master::default() };
    f.masters = Arc::new(vec![master("light", 300.0), master("bold", 700.0)]);
    let glyph = |name: &str, shapes: &dyn Fn(f64) -> Vec<Shape>, anchor: Option<(&str, f64)>, width: &dyn Fn(f64) -> f64| {
        let mut g = Glyph::new(name);
        for (id, w) in WEIGHTS {
            let mut l = Layer::new(id, width(w));
            l.id = id.into();
            l.shapes = shapes(w);
            l.anchors.extend(anchor.map(|(name, x)| Anchor::new(name, x, 700.0)));
            g.layers.push(l);
        }
        Arc::new(g)
    };
    let part = |name: &str, x: f64| Shape::Component(Component::new(name, x, 0.0));
    let advance = |w: f64| w + 220.0;
    f.glyphs = GlyphTable::from_glyphs(vec![
        glyph("base", &|w| vec![Shape::Path(Path::rect(100.0, 0.0, 100.0 + w, 700.0))], Some(("top", 250.0)), &advance),
        glyph("mark", &|_| vec![Shape::Path(Path::rect(-50.0, 720.0, 50.0, 780.0))], Some(("_top", 0.0)), &|_| 0.0),
        glyph("alone", &|_| vec![part("base", 0.0)], None, &advance),
        glyph("beside", &|w| vec![part("base", 0.0), part("base", advance(w))], None, &|w| 2.0 * advance(w)),
        glyph("held", &|_| vec![part("base", 0.0), part("mark", 250.0)], None, &advance),
    ]);
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    s
}

fn layer<'s>(s: &'s Session, glyph: &str, weight: &str) -> &'s Layer {
    s.font().unwrap().glyph(glyph).unwrap().layers.iter().find(|l| l.id == weight).unwrap()
}

fn part<'s>(s: &'s Session, glyph: &str, weight: &str, shape: usize) -> &'s Component {
    match &layer(s, glyph, weight).shapes[shape] {
        Shape::Component(c) => c,
        other => panic!("not a component: {other:?}"),
    }
}

/// The point `reference` of the box of a shape, and the size of the box.
fn measured(s: &mut Session, glyph: &str, weight: &str, shape: usize, reference: &str) -> [f64; 4] {
    let info = run(s, "selection.getInfo", json!({"glyph": glyph, "layer": weight, "shapes": [shape], "referencePoint": reference}));
    ["x", "y", "width", "height"].map(|key| info[key].as_f64().unwrap())
}

fn near(a: &[f64], b: &[f64]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-6)
}

/// The point a transformation is about stands where it did in each weight, for a part that is alone, beside another and
/// held by an anchor, with or without the switch for every weight.
#[test]
fn a_part_is_transformed_about_the_chosen_point_of_its_own_box_in_each_weight() {
    let about = |point: &str| json!({"mode": "box", "boxPoint": point});
    // (the command, its parameters, the point that stays, how far it moves)
    let changes = [
        ("transform.rotateClockwise", json!({"angle": 90, "origin": about("center")}), "center", 0.0),
        ("transform.rotateCounterclockwise", json!({"angle": 17, "origin": about("center")}), "center", 0.0),
        ("transform.scale", json!({"x": 50, "y": 80, "origin": about("topRight")}), "topRight", 0.0),
        ("transform.reverseScale", json!({"x": 50, "origin": about("left")}), "left", 0.0),
        ("transform.slantRight", json!({"angle": 12, "origin": about("center")}), "center", 0.0),
        ("transform.slantUp", json!({"angle": 12, "origin": about("center")}), "center", 0.0),
        ("transform.mirrorHorizontal", json!({"origin": about("center")}), "center", 0.0),
        ("transform.mirrorVertical", json!({"origin": about("center")}), "center", 0.0),
        ("selection.setBoxSize", json!({"width": 200, "referencePoint": "bottomRight"}), "bottomRight", 0.0),
        ("path.transformations", json!({"translate": {"x": 0, "y": 600}, "origin": about("center")}), "center", 600.0),
        ("path.transformations", json!({"translate": {"x": 0, "y": 50}, "scale": {"x": 70}, "origin": about("bottomLeft")}), "bottomLeft", 50.0),
    ];
    for (glyph, shape) in [("alone", 0), ("beside", 1), ("held", 1)] {
        for (id, extra, stays, up) in &changes {
            for every in [false, true] {
                let mut s = session();
                let before = WEIGHTS.map(|(w, _)| measured(&mut s, glyph, w, shape, stays));
                let mut params = json!({"glyph": glyph, "layer": "light", "shapes": [shape], "matchLayers": every});
                params.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
                let reply = run(&mut s, id, params);
                let after = WEIGHTS.map(|(w, _)| measured(&mut s, glyph, w, shape, stays));
                let case = format!("{id} on {glyph}, every weight {every}: {before:?} {after:?} {reply}");
                assert!(near(&after[0][..2], &[before[0][0], before[0][1] + up]), "{case}");
                if every {
                    assert!(near(&after[1][..2], &[before[1][0], before[1][1] + up]), "{case}");
                    assert_eq!(reply["matched"], json!([{"glyph": glyph, "layer": "bold"}]), "{case}");
                } else {
                    assert!(near(&after[1], &before[1]), "{case}");
                }
                run(&mut s, "edit.undo", json!({}));
                let back = WEIGHTS.map(|(w, _)| measured(&mut s, glyph, w, shape, stays));
                assert_eq!(back, before, "one undo step: {case}");
            }
        }
    }
}

/// What alignment would put back is placed by hand and named, and the opposite button gives it back to alignment. What
/// alignment would leave where it is stays with it.
#[test]
fn a_part_is_taken_out_of_alignment_only_when_alignment_would_move_it() {
    let mut s = session();
    let params = |angle: f64| json!({"glyph": "held", "layer": "light", "shapes": [1], "angle": angle, "matchLayers": true});
    let reply = run(&mut s, "transform.rotateClockwise", params(30.0));
    let freed = json!([{"glyph": "held", "layer": "light", "components": [1]}, {"glyph": "held", "layer": "bold", "components": [1]}]);
    assert_eq!(reply["freed"], freed);
    let alignment = |s: &Session| [("light", 0), ("light", 1), ("bold", 1)].map(|(w, i)| part(s, "held", w, i).info.alignment);
    assert_eq!(alignment(&s), [Alignment::Default, Alignment::Disabled, Alignment::Disabled], "the base goes on being placed");
    run(&mut s, "transform.rotateCounterclockwise", params(30.0));
    assert_eq!(alignment(&s), [Alignment::Default; 3]);

    // Slanted about the baseline, a letter of one part stands where alignment has it.
    let width = layer(&s, "alone", "light").width;
    let slant = json!({"glyph": "alone", "layer": "light", "angle": 10, "origin": "baseline"});
    let reply = run(&mut s, "transform.slantRight", slant);
    assert!(reply.get("freed").is_none(), "{reply}");
    assert_eq!(part(&s, "alone", "light", 0).info.alignment, Alignment::Default);
    assert!(part(&s, "alone", "light", 0).affine().as_coeffs()[2] > 0.1);
    // Turned, it is placed by hand and keeps the width of the letter.
    let turn = json!({"glyph": "alone", "layer": "light", "shapes": [0], "angle": 90});
    let reply = run(&mut s, "transform.rotateClockwise", turn);
    assert_eq!(reply["freed"][0]["components"], json!([0]));
    assert_eq!(layer(&s, "alone", "light").width, width);
}

/// Each number of Properties, typed for the light weight: what the bold one becomes with the switch, and that it stays
/// without. Sizes go by the same factor, places by the same distance, turns and scales of a part as they are typed.
#[test]
fn numbers_reach_the_other_weight() {
    let points = |s: &Session, w: &str| -> Vec<(f64, f64)> {
        let Shape::Path(p) = &layer(s, "base", w).shapes[0] else { panic!("no path") };
        p.nodes.iter().map(|n| (n.x, n.y)).collect()
    };
    let mut s = session();
    let bold = points(&s, "bold");
    let base = |extra: Value, every: bool| {
        let mut params = json!({"glyph": "base", "layer": "light", "matchLayers": every});
        params.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        params
    };
    // The box from 100 to 400 becomes half as wide: so does the one from 100 to 440.
    run(&mut s, "selection.setBoxSize", base(json!({"shapes": [0], "width": 150}), false));
    assert_eq!(points(&s, "bold"), bold);
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "selection.setBoxSize", base(json!({"shapes": [0], "width": 150}), true));
    assert!(points(&s, "light").contains(&(250.0, 700.0)) && points(&s, "bold").contains(&(270.0, 700.0)), "{:?}", points(&s, "bold"));
    run(&mut s, "edit.undo", json!({}));

    // A point at 100 goes to 90, and a place of a whole shape up by 30, in both.
    let x = points(&s, "light")[0].0 - 10.0;
    let reply = run(&mut s, "selection.setPosition", base(json!({"points": [[0, 0]], "x": x}), true));
    assert_eq!(points(&s, "bold")[0], (bold[0].0 - 10.0, bold[0].1), "{reply}");
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "selection.setPosition", base(json!({"shapes": [0], "y": 30}), false));
    assert_eq!(points(&s, "bold"), bold);
    run(&mut s, "edit.undo", json!({}));

    // A size of 0 brings the points of each weight to one line of its own.
    let top: Vec<[usize; 2]> = (0..4).filter(|i| bold[*i].1 == 700.0).map(|i| [0, i]).collect();
    run(&mut s, "selection.setBoxSize", base(json!({"points": top, "width": 0, "referencePoint": "topRight"}), true));
    let at = |s: &Session, w: &str| top.iter().map(|[_, i]| points(s, w)[*i].0).collect::<Vec<_>>();
    assert_eq!((at(&s, "light"), at(&s, "bold")), (vec![400.0; 2], vec![440.0; 2]));

    // Turned and scaled alike; placed by hand, moved by the same distance.
    for (w, x) in [("light", 10.0), ("bold", 50.0)] {
        run(&mut s, "component.disableAutomaticAlignment", json!({"glyph": "held", "layer": w, "components": [1]}));
        run(&mut s, "component.setTransform", json!({"glyph": "held", "layer": w, "component": 1, "x": x}));
    }
    let change = json!({"glyph": "held", "layer": "light", "components": [1], "x": 25, "scaleX": 60, "rotation": 15, "matchLayers": true});
    let reply = run(&mut s, "component.setTransform", change);
    assert_eq!((&reply["matched"], &reply["skipped"]), (&json!([{"glyph": "held", "layer": "bold"}]), &json!([])));
    let coeffs = |s: &Session, w: &str| part(s, "held", w, 1).affine().as_coeffs();
    let (light, bold) = (coeffs(&s, "light"), coeffs(&s, "bold"));
    assert!(near(&light[..4], &bold[..4]) && light[4] == 25.0 && bold[4] == 65.0, "{light:?} {bold:?}");
}

/// A weight that is drawn otherwise, or in which the part is locked, is left alone and named; the edit is made.
#[test]
fn a_weight_that_cannot_follow_is_named() {
    let mut s = session();
    let turn = |glyph: &str, shape: usize| json!({"glyph": glyph, "layer": "light", "shapes": [shape], "angle": 90, "matchLayers": true});
    run(&mut s, "path.insertNode", json!({"glyph": "base", "layer": "bold", "segment": [0, 1]}));
    let bold = layer(&s, "base", "bold").clone();
    let reply = run(&mut s, "transform.rotateClockwise", turn("base", 0));
    assert!(reply["skipped"][0]["reason"].as_str().unwrap().contains("BOLD"), "{reply}");
    assert_eq!(layer(&s, "base", "bold").shapes, bold.shapes);

    run(&mut s, "component.disableAutomaticAlignment", json!({"glyph": "held", "layer": "bold", "components": [1]}));
    run(&mut s, "component.lock", json!({"glyph": "held", "layer": "bold", "components": [1]}));
    let locked = part(&s, "held", "bold", 1).clone();
    for (id, params) in [
        ("transform.rotateClockwise", turn("held", 1)),
        ("component.setTransform", json!({"glyph": "held", "layer": "light", "component": 1, "rotation": 5, "matchLayers": true})),
    ] {
        let reply = run(&mut s, id, params);
        assert!(reply["skipped"][0]["reason"].as_str().unwrap().contains("locked"), "{id}: {reply}");
        assert_eq!(*part(&s, "held", "bold", 1), locked, "{id}");
    }
}

/// A shape of a drawing: whether it is closed, and its points with their types; for a part its place and its letter.
type Drawn = (bool, Vec<(f64, f64, String)>);

fn shapes(layer: &Layer) -> Vec<Drawn> {
    let one = |shape: &Shape| match shape {
        Shape::Path(p) => (p.closed, p.nodes.iter().map(|n| (n.x, n.y, format!("{:?}", n.kind))).collect()),
        Shape::Component(c) => {
            let [.., x, y] = c.affine().as_coeffs();
            (true, vec![(x, y, c.glyph.clone())])
        }
        other => panic!("neither path nor part: {other:?}"),
    };
    layer.shapes.iter().map(one).collect()
}

/// The font of [`session`] with letters to draw in: `empty`; `lone`, empty and without a drawing for Bold; `line`, an open
/// path; `odd`, whose Bold has a point more; `undrawn`, whose Bold is empty. The right side of what is drawn stands at 400
/// in Light and at 440 in Bold.
fn to_draw_in() -> Session {
    let mut s = session();
    s.edit("letters to draw in", |font| {
        Arc::make_mut(&mut font.info).settings.grid_length = Some(10.0);
        for name in ["empty", "lone", "line", "odd", "undrawn"] {
            font.add_glyph(name, Vec::new(), 600.0)?;
        }
        font.glyph_mut("lone")?.layers.retain(|l| l.id == "light");
        for name in ["line", "odd", "undrawn"] {
            let mut g = font.glyph_mut(name)?;
            for l in &mut g.layers {
                let right = if l.id == "light" { 400.0 } else { 440.0 };
                let mut path = Path::rect(100.0, 0.0, right, 700.0);
                if name == "line" {
                    path = Path::new(false, [(100.0, 0.0), (100.0, 700.0), (right, 700.0)].map(|(x, y)| Node::new(x, y, NodeKind::Line)).to_vec());
                }
                if name != "undrawn" || l.id == "light" {
                    l.shapes = vec![Shape::Path(path)];
                }
            }
        }
        Ok(())
    })
    .unwrap();
    run(&mut s, "path.insertNode", json!({"glyph": "odd", "layer": "bold", "segment": [0, 1]}));
    run(&mut s, "pixel.addPixelGlyph", json!({}));
    s
}

/// The steps of each way to add to the Light drawing of `glyph`, whose next shape has the index `next`: one batch for each
/// undo step.
fn ways(glyph: &str, next: usize) -> Vec<(&'static str, Vec<Vec<Value>>)> {
    let step = |id: &str, extra: Value| {
        let mut params = json!({"glyph": glyph, "layer": "light"});
        params.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        json!({"command": id, "params": params})
    };
    let nodes = |list: &[(i32, i32)]| list.iter().map(|(x, y)| json!({"x": x, "y": y})).collect::<Vec<_>>();
    let path = |closed: bool, list: &[(i32, i32)]| step("path.addPath", json!({"closed": closed, "nodes": nodes(list)}));
    let join = |a: [usize; 2]| step("path.connectNodes", json!({"points": [a, [next + 1, 0]]}));
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg"><path d="M0 0H50V50H0Z"/></svg>"#;
    let rectangle = |x: i32| step("path.addRectangle", json!({"x": x, "y": 100, "width": 20, "height": 100, "holes": true}));
    let mut out = vec![
        ("a closed path", vec![vec![path(true, &[(200, 100), (250, 100), (250, 200)])]]),
        ("an open path", vec![vec![path(false, &[(200, 100), (250, 100), (250, 200)])]]),
        ("a rectangle inside", vec![vec![rectangle(200)]]),
        // Inside the Bold stem and outside the Light one: both run the same way round.
        ("a rectangle at the edge", vec![vec![rectangle(410)]]),
        ("an ellipse", vec![vec![step("path.addEllipse", json!({"x": 200, "y": 100, "width": 100, "height": 200, "holes": true}))]]),
        ("a paste", vec![vec![step("edit.paste", json!({"svg": svg, "at": [150, 150]}))]]),
        ("pixels", vec![vec![step("pixel.setPixels", json!({"cells": [[20, 20], [21, 20]], "mode": "add"}))]]),
        ("from the sketch", vec![vec![step("path.addSelectionToBackground", json!({"side": "background"}))]]),
        (
            "the pen, point by point",
            vec![
                vec![path(false, &[(150, 100)])],
                vec![path(false, &[(150, 100), (250, 100)]), join([next, 0])],
                vec![path(false, &[(250, 100), (250, 300)]), join([next, 1])],
                vec![
                    path(false, &[(250, 300), (150, 100)]),
                    join([next, 2]),
                    step("path.closeOpenPaths", json!({"shapes": [next]})),
                    step("path.reverseContours", json!({"shapes": [next], "holes": true})),
                ],
            ],
        ),
    ];
    if glyph == "line" {
        // The path that is there is drawn on, from its end, from its start and from its first point again.
        let on = |a: [usize; 2]| step("path.connectNodes", json!({"points": [a, [1, 0]]}));
        out.push(("on from the end", vec![vec![path(false, &[(400, 700), (500, 300)]), on([0, 2])]]));
        let turned = step("path.reverseContours", json!({"shapes": [0]}));
        out.push(("on from the start", vec![vec![path(false, &[(100, 0), (300, 50)]), on([0, 0]), turned]]));
        out.push(("back to one point", vec![vec![step("edit.delete", json!({"shapes": [0]})), path(false, &[(100, 0)])]]));
    }
    out
}

/// What is added to a drawing goes to the weights that matched it, whatever adds it: what is new stands at the same place,
/// what was there stays where the weight has it, the shapes match after every step, and each step is one undo.
#[test]
fn what_is_added_goes_to_the_weights_that_matched() {
    let sketch = json!({"glyph": "", "layer": "light", "side": "background", "x": 180, "y": 300, "width": 40, "height": 60});
    for (glyph, next, follows) in
        [("empty", 0, true), ("lone", 0, true), ("base", 1, true), ("line", 1, true), ("odd", 1, false), ("undrawn", 1, false)]
    {
        for (way, batches) in ways(glyph, next) {
            let mut s = to_draw_in();
            let mut sketch = sketch.clone();
            sketch["glyph"] = json!(glyph);
            run(&mut s, "path.addRectangle", sketch);
            for (n, steps) in batches.into_iter().enumerate() {
                let before = Arc::clone(&s.doc().unwrap().font);
                let (count, bold) = (s.doc().unwrap().history.undo.len(), before.glyph(glyph).unwrap().layer("bold").cloned());
                let light = shapes(layer(&s, glyph, "light"));
                let batch = json!({"label": way, "steps": steps, "matchAdded": {"glyphs": [glyph], "layer": "light"}});
                let reply = run(&mut s, "command.batch", batch.clone());
                let case = format!("{way}, step {n}, in {glyph}: {reply}");
                let now = shapes(layer(&s, glyph, "light"));
                assert_ne!(now, light, "{case}");
                if follows {
                    // The points of the right side stand further to the right in Bold.
                    let there = |x: f64, y: f64| if x == 400.0 && (y == 0.0 || y == 700.0) { 440.0 } else { x };
                    let expected: Vec<_> = now
                        .iter()
                        .map(|(closed, points)| (*closed, points.iter().map(|(x, y, kind)| (there(*x, *y), *y, kind.clone())).collect::<Vec<_>>()))
                        .collect();
                    assert_eq!(shapes(layer(&s, glyph, "bold")), expected, "{case}");
                    assert_eq!((&reply["matched"], &reply["skipped"]), (&json!([{"glyph": glyph, "layer": "bold"}]), &json!([])), "{case}");
                } else {
                    assert_eq!(s.font().unwrap().glyph(glyph).unwrap().layer("bold").cloned(), bold, "{case}");
                    assert_eq!(reply["matched"], json!([]), "{case}");
                    assert!(reply["skipped"][0]["reason"].as_str().unwrap().contains("BOLD"), "{case}");
                }
                assert_eq!(s.doc().unwrap().history.undo.len(), count + 1, "{case}");
                run(&mut s, "edit.undo", json!({}));
                assert!(*s.doc().unwrap().font == *before, "one undo takes it back: {case}");
                run(&mut s, "command.batch", batch);
            }
        }
    }
}
