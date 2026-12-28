//! Special layer commands: layers.setIntermediate, layers.clearIntermediate,
//! layers.setAlternate, layers.clearAlternate, layers.reInterpolate, glyph.setShapeOrder and
//! glyph.swapShapes, on fonts built in code.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_model::PerAxis;
use std::sync::Arc;

use glyphcraft_engine::cmd::special_layers::{Begins, begins_from};
use glyphcraft_engine::interp::instance::interpolate_layer;
use glyphcraft_engine::interp::{AlternateSet, Designspace, GlyphSources, InterpOptions, Location, RangeSet};
use glyphcraft_engine::model::corner::{CornerHint, corner_hint};
use glyphcraft_engine::model::{Axis, Font, Glyph, GlyphTable, Layer, Master, Node, NodeKind, Path, Shape};
use glyphcraft_engine::{EngineError, Session};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

/// The refusal message; panics when the command succeeds or the font changed.
fn refused(s: &mut Session, id: &str, p: Value) -> String {
    let before = s.documents()[0].font.clone();
    let message = match s.execute(id, &p) {
        Err(EngineError::BadParams { message, .. }) => message,
        other => panic!("{id} {p}: expected a refusal, got {other:?}"),
    };
    assert!(Arc::ptr_eq(&before, &s.documents()[0].font), "{id}: a refused command changed the font");
    message
}

fn rect(x0: f64, w: f64) -> Shape {
    Shape::Path(Path::rect(x0, 0.0, x0 + w, 700.0))
}

fn layer(master: &str, id: &str, shapes: Vec<Shape>) -> Layer {
    let mut l = Layer::new(master, 500.0);
    l.id = id.into();
    l.shapes = shapes;
    l
}

/// A weight axis with `masters` (id, weight) and the glyph `e`, whose layers are `layers`.
fn session(masters: &[(&str, f64)], layers: Vec<Layer>) -> Session {
    let mut f = Font::new("Special");
    f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
    f.masters = Arc::new(
        masters
            .iter()
            .map(|(id, w)| Master { id: (*id).into(), name: (*id).into(), location: PerAxis::as_read(vec![*w]), ..Master::default() })
            .collect(),
    );
    let mut e = Glyph::new("e");
    e.layers = layers;
    f.glyphs = GlyphTable::from_glyphs(vec![Arc::new(e)]);
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    s
}

/// Thin (100) and Black (900), `e` a box 100 wide on Thin and 300 on Black, and a backup layer
/// `b` under Thin.
fn two_masters() -> Session {
    session(
        &[("thin", 100.0), ("black", 900.0)],
        vec![
            layer("thin", "thin", vec![rect(0.0, 100.0)]),
            layer("black", "black", vec![rect(0.0, 300.0)]),
            layer("thin", "b", vec![rect(0.0, 10.0)]),
        ],
    )
}

fn e_layer(s: &Session, id: &str) -> Layer {
    s.font().unwrap().glyph("e").unwrap().layers.iter().find(|l| l.id == id).unwrap().clone()
}

fn right_edge(l: &Layer) -> f64 {
    match l.shapes.first() {
        Some(Shape::Path(p)) => p.nodes.iter().map(|n| n.x).fold(f64::NEG_INFINITY, f64::max),
        other => panic!("expected a path, got {other:?}"),
    }
}

/// What Reorder Shapes runs: a new order in one master leaves the others as they are, and one Undo brings it back.
#[test]
fn a_new_shape_order_in_one_master_is_one_undo_step() {
    let boxes = || vec![rect(0.0, 100.0), rect(200.0, 50.0), rect(400.0, 20.0)];
    let mut s = session(&[("thin", 100.0), ("black", 900.0)], vec![layer("thin", "thin", boxes()), layer("black", "black", boxes())]);
    let before = (e_layer(&s, "thin").shapes, e_layer(&s, "black").shapes);
    let step = json!({"command": "glyph.setShapeOrder", "params": {"glyph": "e", "layer": "black", "order": [2, 0, 1]}});
    run(&mut s, "command.batch", json!({"label": "Reorder Shapes", "steps": [step]}));
    assert_eq!(e_layer(&s, "thin").shapes, before.0);
    let [first, second, third] = [2, 0, 1].map(|i: usize| before.1[i].clone());
    assert_eq!(e_layer(&s, "black").shapes, vec![first, second, third]);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!((e_layer(&s, "thin").shapes, e_layer(&s, "black").shapes), before);
}

#[test]
fn layers_set_intermediate_and_clear_intermediate() {
    let mut s = two_masters();
    let out = run(&mut s, "layers.setIntermediate", json!({"glyph": "e", "layer": "b", "coordinates": {"wght": 400}}));
    assert_eq!(out["label"], "{400}");
    assert_eq!(out["coordinates"], json!({"wght": 400.0}));
    assert_eq!(e_layer(&s, "b").info.attrs.coordinates, PerAxis::as_read(vec![Some(400.0)]));

    let m = refused(&mut s, "layers.setIntermediate", json!({"glyph": "e", "layer": "b", "coordinates": {"wght": 2000}}));
    assert!(m.contains("outside the range"), "{m}");
    let m = refused(&mut s, "layers.setIntermediate", json!({"glyph": "e", "layer": "b", "coordinates": {"wght": null}}));
    assert!(m.contains("same location"), "an empty coordinate lands on Thin's own layer: {m}");
    refused(&mut s, "layers.setIntermediate", json!({"glyph": "e", "layer": "b", "coordinates": {"wdth": 50}}));
    refused(&mut s, "layers.setIntermediate", json!({"glyph": "e", "layer": "thin", "coordinates": {"wght": 400}}));

    let out = run(&mut s, "layers.clearIntermediate", json!({"glyph": "e", "layer": "b"}));
    assert_eq!(out["label"], Value::Null, "a backup layer again");
    assert!(e_layer(&s, "b").info.attrs.coordinates.is_empty());
    refused(&mut s, "layers.clearIntermediate", json!({"glyph": "e", "layer": "b"}));
}

#[test]
fn layers_set_alternate_and_clear_alternate() {
    let mut s = two_masters();
    let out = run(&mut s, "layers.setAlternate", json!({"glyph": "e", "layer": "b", "ranges": {"wght": {"min": 600}}}));
    assert_eq!(out["label"], "[600‹wg]");
    let rule = e_layer(&s, "b").info.attrs.axis_rules.values().map(|r| (r.min, r.max)).collect::<Vec<_>>();
    assert_eq!(rule, [(Some(600.0), None)]);

    let m = refused(&mut s, "layers.setAlternate", json!({"glyph": "e", "layer": "b", "ranges": {"wght": {"min": 700, "max": 300}}}));
    assert!(m.contains("minimum"), "{m}");
    refused(&mut s, "layers.setAlternate", json!({"glyph": "e", "layer": "b", "ranges": {"wght": {"low": 1}}}));
    refused(&mut s, "layers.setAlternate", json!({"glyph": "e", "layer": "thin", "ranges": {}}));
    // A master layer may carry a range; an intermediate layer keeps its coordinates.
    assert_eq!(run(&mut s, "layers.setAlternate", json!({"glyph": "e", "layer": "black", "ranges": {"wght": {"max": 800}}}))["label"], "[wg‹800]");
    run(&mut s, "layers.setIntermediate", json!({"glyph": "e", "layer": "b", "coordinates": {"wght": 400}}));
    assert_eq!(run(&mut s, "layers.clearAlternate", json!({"glyph": "e", "layer": "b"}))["label"], "{400}");
    assert!(e_layer(&s, "b").info.attrs.axis_rules.is_empty());
    refused(&mut s, "layers.clearAlternate", json!({"glyph": "e", "layer": "b"}));
}

/// Six masters on two axes and the glyph `e`, a box on each, with a backup layer `b` under the first; the masters' ids.
fn six_masters() -> (Session, Vec<String>) {
    let places: Vec<(String, f64, f64)> =
        [75.0, 100.0].into_iter().flat_map(|wd| [100.0, 400.0, 900.0].map(|wg| (format!("m{wg}-{wd}"), wg, wd))).collect();
    let mut f = Font::new("Special");
    let axis = |name: &str, tag: &str| Axis { name: name.into(), tag: tag.into(), ..Axis::default() };
    f.axes = vec![axis("Weight", "wght"), axis("Width", "wdth")].into();
    let master = |(id, wg, wd): &(String, f64, f64)| Master {
        id: id.clone(),
        name: id.clone(),
        location: PerAxis::as_read(vec![*wg, *wd]),
        ..Master::default()
    };
    f.masters = Arc::new(places.iter().map(master).collect());
    let mut e = Glyph::new("e");
    e.layers = places.iter().map(|(id, wg, wd)| layer(id, id, vec![rect(0.0, wg / 4.0 + wd)])).collect();
    e.layers.push(layer(&places[0].0, "b", vec![rect(0.0, 10.0)]));
    let mut spare = Glyph::new("o");
    spare.layers = places.iter().map(|(id, ..)| layer(id, id, vec![rect(0.0, 50.0)])).collect();
    f.glyphs = GlyphTable::from_glyphs(vec![Arc::new(e), Arc::new(spare)]);
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    (s, places.into_iter().map(|p| p.0).collect())
}

/// The layers of `glyph` without their ids: what interpolates and what is exported.
fn drawings(s: &Session, glyph: &str) -> Vec<(String, Vec<Shape>, Value)> {
    let font = s.font().unwrap();
    let layers = &font.glyph(glyph).unwrap().layers;
    layers.iter().map(|l| (l.master.clone(), l.shapes.clone(), serde_json::to_value(&l.info.attrs).unwrap())).collect()
}

/// For All Masters sets up an alternate shape over six masters in one undo step, as adding and setting a layer under
/// each master by hand does: same layers, same sources. The layers of one list take a range together and lose it
/// together, and a second run finds nothing to add.
#[test]
fn for_all_masters_sets_up_what_layers_added_by_hand_do() {
    let ranges = json!({"wght": {"min": 600}});
    let (mut s, masters) = six_masters();
    let before = s.font().unwrap().clone();
    let steps = s.doc().unwrap().history.undo.len();
    let out = run(&mut s, "layers.setAlternate", json!({"glyph": "e", "layer": "b", "allMasters": true, "ranges": ranges}));
    assert_eq!(s.doc().unwrap().history.undo.len(), steps + 1, "one undo step");
    let rows = out["layers"].as_array().unwrap();
    assert_eq!((rows.len(), &rows[0]["layer"], &rows[0]["added"]), (6, &json!("b"), &json!(false)), "{out}");
    assert!(rows.iter().all(|r| r["label"] == "[600‹wg]") && rows[1..].iter().all(|r| r["added"] == true), "{out}");

    let (mut hand, _) = six_masters();
    run(&mut hand, "layers.setAlternate", json!({"glyph": "e", "layer": "b", "ranges": ranges}));
    for m in &masters[1..] {
        let id = run(&mut hand, "layers.addBackupLayer", json!({"glyphs": ["e"], "master": m, "name": "x"}))["layer"].clone();
        run(&mut hand, "layers.setAlternate", json!({"glyph": "e", "layer": id, "ranges": ranges}));
    }
    assert_eq!(drawings(&s, "e"), drawings(&hand, "e"));
    let sources = |s: &Session| -> Vec<(RangeSet, Vec<(String, Location)>)> {
        let font = s.font().unwrap();
        let sources = GlyphSources::of(font, &Designspace::new(font).unwrap(), "e").unwrap();
        let places = |a: &AlternateSet| a.sources.iter().map(|x| (x.master.clone(), x.location.clone())).collect();
        sources.alternates.iter().map(|a| (a.ranges.clone(), places(a))).collect()
    };
    let (one, by_hand) = (sources(&s), sources(&hand));
    assert_eq!(one, by_hand);
    assert_eq!((one.len(), one[0].1.len()), (1, 6));
    let m = refused(&mut s, "layers.setAlternate", json!({"glyphs": ["e"], "allMasters": true, "ranges": ranges}));
    assert!(m.contains("every master"), "{m}");

    // The layers of a list change together.
    let ids: Vec<Value> = rows.iter().map(|r| r["layer"].clone()).collect();
    let out = run(&mut s, "layers.setAlternate", json!({"glyph": "e", "layers": ids, "ranges": {"wght": {"min": 700}}}));
    assert!(out["layers"].as_array().unwrap().iter().all(|r| r["label"] == "[700‹wg]"), "{out}");
    let out = run(&mut s, "layers.clearAlternate", json!({"glyph": "e", "layers": ids}));
    assert_eq!(out["layers"].as_array().unwrap().len(), 6);
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(s.font().unwrap().glyphs, before.glyphs, "undone");

    // Other glyphs get a layer under each master; a layer that is not the glyph's, or no layer, is refused.
    let out = run(&mut s, "layers.setAlternate", json!({"glyph": "e", "layer": "b", "allMasters": true, "glyphs": ["e", "o"], "ranges": ranges}));
    assert_eq!(out["layers"].as_array().unwrap().iter().filter(|r| r["glyph"] == "o").count(), 6, "{out}");
    refused(&mut s, "layers.setAlternate", json!({"glyph": "e", "layers": ["b", "none"], "ranges": ranges}));
    refused(&mut s, "layers.setAlternate", json!({"glyph": "e", "ranges": ranges}));
}

/// Intermediate layers for all masters: one per place the coordinates and the masters' own give, none where the glyph
/// has a source already. Two layers of a list that land in one place are refused.
#[test]
fn for_all_masters_adds_one_intermediate_layer_per_place() {
    let (mut s, masters) = six_masters();
    let at = json!({"wght": 650, "wdth": null});
    let out = run(&mut s, "layers.setIntermediate", json!({"glyph": "e", "layer": "b", "allMasters": true, "coordinates": at}));
    let rows = out["layers"].as_array().unwrap();
    assert_eq!(rows.len(), 2, "one at each width: {out}");
    assert_eq!((&rows[0]["layer"], &rows[0]["label"]), (&json!("b"), &json!("{650, 75}")));
    assert_eq!((&rows[1]["added"], &rows[1]["label"]), (&json!(true), &json!("{650, 100}")));
    let added = e_layer(&s, rows[1]["layer"].as_str().unwrap());
    assert_eq!((added.master.as_str(), &added.shapes), (masters[3].as_str(), &e_layer(&s, &masters[3]).shapes), "a copy of its master layer");
    refused(&mut s, "layers.setIntermediate", json!({"glyphs": ["e"], "allMasters": true, "coordinates": at}));

    let other = run(&mut s, "layers.addBackupLayer", json!({"glyphs": ["e"], "master": masters[1], "name": "x"}))["layer"].clone();
    let m = refused(&mut s, "layers.setIntermediate", json!({"glyph": "e", "layers": ["b", other], "coordinates": {"wght": 500}}));
    assert!(m.contains("same location"), "{m}");
    refused(&mut s, "layers.setIntermediate", json!({"glyph": "e", "layers": [masters[0], "b"], "coordinates": {"wght": 500}}));
}

/// A source added at a location is the interpolation there, so it changes no instance at that location; it is one undo
/// step and cannot be added twice.
#[test]
fn layers_add_intermediate_draws_the_interpolation_and_changes_nothing_there() {
    let mut s = two_masters();
    let at = |s: &Session, w: f64| {
        let font = s.font().unwrap();
        let sources = GlyphSources::of(font, &Designspace::new(font).unwrap(), "e").unwrap();
        interpolate_layer(font, &sources, &Location(vec![w]), &InterpOptions::default()).unwrap()
    };
    let (before, between) = (at(&s, 300.0), at(&s, 200.0));
    let out = run(&mut s, "layers.addIntermediate", json!({"glyph": "e", "location": {"wght": 300}}));
    assert_eq!((out["master"].as_str(), out["label"].as_str()), (Some("thin"), Some("{300}")), "the nearest master");
    let added = e_layer(&s, out["layer"].as_str().unwrap());
    assert_eq!((right_edge(&added), added.width), (right_edge(&before), before.width));
    assert_eq!(added.info.attrs.coordinates, PerAxis::as_read(vec![Some(300.0)]));
    assert!((right_edge(&at(&s, 300.0)) - right_edge(&before)).abs() < 1e-6, "nothing moves at the location");
    assert!((right_edge(&at(&s, 200.0)) - right_edge(&between)).abs() < 1.0, "nor between it and the master");

    let m = refused(&mut s, "layers.addIntermediate", json!({"glyph": "e", "location": {"wght": 300}}));
    assert!(m.contains("already has a source there"), "{m}");
    refused(&mut s, "layers.addIntermediate", json!({"glyph": "e", "location": {"wght": 100}}));
    refused(&mut s, "layers.addIntermediate", json!({"glyph": "e", "location": {"wght": 2000}}));
    refused(&mut s, "layers.addIntermediate", json!({"glyph": "e", "location": {"opsz": 12}}));
    refused(&mut s, "layers.addIntermediate", json!({"glyph": "e", "location": {}}));
    let count = s.font().unwrap().glyph("e").unwrap().layers.len();
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(s.font().unwrap().glyph("e").unwrap().layers.len(), count - 1, "one undo step");
}

#[test]
fn layers_re_interpolate_equals_the_interpolation_at_the_layer_location() {
    // A backup layer at weight 500: what the glyph interpolates to there.
    let mut s = two_masters();
    let expected = {
        let font = s.font().unwrap();
        let sources = GlyphSources::of(font, &Designspace::new(font).unwrap(), "e").unwrap();
        interpolate_layer(font, &sources, &Location(vec![500.0]), &InterpOptions::default()).unwrap()
    };
    let m = refused(&mut s, "layers.reInterpolate", json!({"glyph": "e", "layer": "b"}));
    assert!(m.contains("location"), "a backup layer needs a location: {m}");
    let out = run(&mut s, "layers.reInterpolate", json!({"glyph": "e", "layer": "b", "location": {"wght": 500}}));
    assert_eq!(out, json!({"glyphs": ["e"], "skipped": []}));
    let b = e_layer(&s, "b");
    assert_eq!((b.shapes.clone(), b.width), (expected.shapes, expected.width));
    assert_eq!(right_edge(&b), 200.0);
    assert_eq!(b.info.name, None, "the layer keeps its own id and attributes");

    // A master layer is interpolated from the other masters, leaving its own drawing out, in one
    // undo step.
    let mut s = session(
        &[("thin", 100.0), ("regular", 500.0), ("black", 900.0)],
        vec![
            layer("thin", "thin", vec![rect(0.0, 100.0)]),
            layer("regular", "regular", vec![rect(0.0, 999.0)]),
            layer("black", "black", vec![rect(0.0, 300.0)]),
        ],
    );
    run(&mut s, "layers.reInterpolate", json!({"glyphs": ["e"], "layer": "regular"}));
    assert_eq!(right_edge(&e_layer(&s, "regular")), 200.0);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(right_edge(&e_layer(&s, "regular")), 999.0);

    // The only master on its side of the origin: the pace is that of the masters it is carried on from.
    let mut s = session(
        &[("thin", 200.0), ("black", 700.0), ("hair", 100.0)],
        vec![
            layer("thin", "thin", vec![rect(0.0, 100.0)]),
            layer("black", "black", vec![rect(0.0, 300.0)]),
            layer("hair", "hair", vec![rect(0.0, 999.0)]),
        ],
    );
    let out = run(&mut s, "layers.reInterpolate", json!({"glyphs": ["e"], "layer": "hair"}));
    assert_eq!((right_edge(&e_layer(&s, "hair")), &out["limited"]), (60.0, &Value::Null));

    // An intermediate layer is interpolated at its coordinates.
    let mut s = two_masters();
    run(&mut s, "layers.setIntermediate", json!({"glyph": "e", "layer": "b", "coordinates": {"wght": 300}}));
    run(&mut s, "layers.reInterpolate", json!({"glyph": "e", "layer": "b"}));
    assert_eq!(right_edge(&e_layer(&s, "b")), 150.0);
}

/// A second drawing has only the first to begin again from; a third goes on as the two before it do.
#[test]
fn a_drawing_the_others_do_not_reach_would_be_a_copy() {
    let drawing = |id: &str, right: f64| layer(id, id, vec![rect(0.0, right)]);
    let two = session(&[("regular", 400.0), ("bold", 700.0)], vec![drawing("regular", 80.0), drawing("bold", 140.0)]);
    assert_eq!(begins(&two, "bold"), Begins::Copy("regular".into()));

    let places = [("light", 300.0), ("regular", 400.0), ("bold", 700.0)];
    let mut three = session(&places, vec![drawing("light", 60.0), drawing("regular", 80.0), drawing("bold", 999.0)]);
    assert_eq!(begins(&three, "regular"), Begins::Blend);
    assert_eq!(beyond(&three, "bold"), Some(vec![("light".to_string(), -3.0), ("regular".to_string(), 4.0)]));
    run(&mut three, "layers.reInterpolate", json!({"glyph": "e", "layer": "bold"}));
    assert_eq!(right_edge(&e_layer(&three, "bold")), 140.0);
}

/// A handle that gets shorter from Light to Regular has no length left on the way to Bold. It follows its segment there,
/// and the drawing has whole units.
#[test]
fn a_handle_does_not_point_back_in_a_drawing_that_is_carried_on() {
    // A stem 300 high with a round shoulder: its side goes straight up to `node` and on to the handle.
    let shoulder = |right: f64, node: f64, handle: f64| -> Shape {
        let on = |x: f64, y: f64, kind: NodeKind| Node::new(x, y, kind);
        let mut nodes = vec![
            on(0.0, 0.0, NodeKind::Line),
            on(right, 0.0, NodeKind::Line),
            on(right, node, NodeKind::Line),
            on(right, handle, NodeKind::OffCurve),
            on(right - 20.0, 500.0, NodeKind::OffCurve),
            on(right - 60.0, 500.0, NodeKind::Curve),
            on(0.0, 500.0, NodeKind::Line),
        ];
        nodes[2].smooth = true;
        Shape::Path(Path::new(true, nodes))
    };
    let places = [("light", 300.0), ("regular", 400.0), ("bold", 700.0)];
    let drawings = [("light", shoulder(100.5, 349.0, 460.0)), ("regular", shoulder(120.0, 369.0, 420.0)), ("bold", rect(0.0, 10.0))];
    let mut s = session(&places, drawings.into_iter().map(|(id, shape)| layer(id, id, vec![shape])).collect());
    let out = run(&mut s, "layers.reInterpolate", json!({"glyph": "e", "layer": "bold"}));
    assert_eq!(out, json!({"glyphs": ["e"], "skipped": []}));
    let bold = e_layer(&s, "bold");
    let Some(Shape::Path(path)) = bold.shapes.first() else { panic!("{bold:?}") };
    let at = |i: usize| (path.nodes[i].x, path.nodes[i].y);
    assert_eq!(at(2), (179.0, 429.0), "the nodes go on in a straight line");
    assert_eq!(at(3).0, 179.0, "the shoulder begins upright");
    assert!(at(3).1 > 429.0 && at(3).1 < 500.0, "{path:?}");
    assert!(path.nodes.iter().all(|n| n.x.fract() == 0.0 && n.y.fract() == 0.0), "{path:?}");
}

/// Two bars that come nearer from Light to Regular would lie across each other in Bold.
#[test]
fn a_drawing_that_would_fold_is_carried_on_less_far_and_named() {
    let bars = |inner: f64| vec![rect(0.0, inner), rect(200.0 - inner, inner)];
    let places = [("light", 300.0), ("regular", 400.0), ("bold", 700.0)];
    let mut s = session(&places, vec![layer("light", "light", bars(50.0)), layer("regular", "regular", bars(65.0)), layer("bold", "bold", vec![])]);
    let out = run(&mut s, "layers.reInterpolate", json!({"glyph": "e", "layer": "bold"}));
    assert_eq!(out["limited"], json!([{"glyph": "e", "layer": "bold", "share": 0.75}]));
    assert_eq!(right_edge(&e_layer(&s, "bold")), 99.0);

    // A style there that becomes a drawing.
    let mut s = session(&places[..2], vec![layer("light", "light", bars(50.0)), layer("regular", "regular", bars(65.0))]);
    run(&mut s, "font.instance.add", json!({"styleName": "Bold", "axes": {"wght": 700}}));
    let out = run(&mut s, "font.instance.toMaster", json!({"instance": {"name": "Bold"}}));
    let id = out["master"]["id"].as_str().unwrap().to_string();
    assert_eq!(out["limited"], json!([{"glyph": "e", "layer": id, "share": 0.75}]));
    assert_eq!(right_edge(&e_layer(&s, &id)), 99.0);
}

/// The drawings that are carried on to `id`, with their parts to a thousandth.
fn beyond(s: &Session, id: &str) -> Option<Vec<(String, f64)>> {
    let Begins::Beyond(mut parts) = begins(s, id) else { return None };
    parts.iter_mut().for_each(|(_, part)| *part = (*part * 1000.0).round() / 1000.0);
    parts.sort_by(|a, b| a.0.cmp(&b.0));
    Some(parts)
}

fn begins(s: &Session, id: &str) -> Begins {
    begins_from(s.font().unwrap(), s.font().unwrap().glyph("e").unwrap(), id)
}

const PLACES: [(&str, f64); 3] = [("light", 300.0), ("regular", 400.0), ("bold", 700.0)];

/// `e` in Light, Regular and Bold, the font starting from Light: as many boxes as wide as given in each.
fn in_three(widths: [&[f64]; 3]) -> Session {
    let of = |((id, _), widths): (&(&str, f64), &[f64])| layer(id, id, widths.iter().map(|w| rect(0.0, *w)).collect());
    session(&PLACES, PLACES.iter().zip(widths).map(of).collect())
}

/// Whichever weight has the only drawing, the one the font starts from or another, every other weight gets a copy of it.
#[test]
fn the_only_drawing_of_a_glyph_is_copied_to_every_weight() {
    for drawn in 0..3 {
        for target in (0..3).filter(|target| *target != drawn) {
            let mut widths: [&[f64]; 3] = [&[], &[], &[]];
            widths[drawn] = &[80.0];
            let (mut s, from, to) = (in_three(widths), PLACES[drawn].0, PLACES[target].0);
            assert_eq!(begins(&s, to), Begins::Copy(from.into()), "{from} to {to}");
            run(&mut s, "layers.reInterpolate", json!({"glyph": "e", "layer": to}));
            for (i, (id, _)) in PLACES.iter().enumerate() {
                assert_eq!(e_layer(&s, id).shapes.len(), usize::from(i == drawn || i == target), "{from} to {to}: {id}");
            }
            assert_eq!(e_layer(&s, to).shapes, e_layer(&s, from).shapes, "{from} to {to}");
        }
    }
}

/// Weights with nothing drawn have no say, and the font may start from the drawing that begins again.
#[test]
fn a_drawing_begins_again_from_those_that_are_drawn() {
    let cases: [([&[f64]; 3], &str, f64); 4] = [
        ([&[], &[80.0], &[140.0]], "light", 60.0),
        ([&[999.0], &[80.0], &[140.0]], "light", 60.0),
        ([&[60.0], &[], &[140.0]], "regular", 80.0),
        ([&[60.0], &[80.0], &[]], "bold", 140.0),
    ];
    for (widths, to, width) in cases {
        let mut s = in_three(widths);
        assert_eq!((begins(&s, to) == Begins::Blend, beyond(&s, to).is_some()), (to == "regular", to != "regular"), "{widths:?}");
        run(&mut s, "layers.reInterpolate", json!({"glyph": "e", "layer": to}));
        assert!((right_edge(&e_layer(&s, to)) - width).abs() < 1e-6, "{widths:?}");
    }
    assert_eq!(begins(&in_three([&[], &[80.0], &[]]), "regular"), Begins::Nothing);
    assert_eq!(begins(&in_three([&[], &[], &[]]), "bold"), Begins::Nothing);
    let mut apart = in_three([&[60.0], &[], &[140.0, 20.0]]);
    assert_eq!(begins(&apart, "regular"), Begins::Not);
    refused(&mut apart, "layers.reInterpolate", json!({"glyph": "e", "layer": "regular"}));
}

#[test]
fn glyph_set_shape_order_and_swap_shapes() {
    let mut s = session(&[("m", 400.0)], vec![layer("m", "m", vec![rect(0.0, 10.0), rect(100.0, 20.0), rect(200.0, 30.0)])]);
    let edges = |s: &Session| -> Vec<f64> {
        e_layer(s, "m")
            .shapes
            .iter()
            .map(|sh| match sh {
                Shape::Path(p) => p.nodes.iter().map(|n| n.x).fold(f64::NEG_INFINITY, f64::max),
                _ => f64::NAN,
            })
            .collect()
    };
    // A corner on the third path, which moves to the front.
    s.edit("corner", |font| {
        font.glyph_mut("e")?.layer_mut("m").unwrap().info.hints.push(CornerHint::new("_corner.a", 2, 1).to_hint());
        Ok(())
    })
    .unwrap();
    let out = run(&mut s, "glyph.setShapeOrder", json!({"glyph": "e", "layer": "m", "order": [2, 0, 1]}));
    assert_eq!(out["order"], json!([2, 0, 1]));
    assert_eq!(edges(&s), [230.0, 10.0, 120.0]);
    let hints: Vec<CornerHint> = e_layer(&s, "m").info.hints.iter().map(|h| corner_hint(h).unwrap().unwrap()).collect();
    assert_eq!(hints, [CornerHint::new("_corner.a", 0, 1)], "the hint follows its path");
    for bad in [json!([0, 0, 1]), json!([0, 1]), json!([0, 1, 3])] {
        let m = refused(&mut s, "glyph.setShapeOrder", json!({"glyph": "e", "layer": "m", "order": bad}));
        assert!(m.contains("not a permutation"), "{m}");
    }

    run(&mut s, "glyph.swapShapes", json!({"glyph": "e", "layer": "m", "a": 0, "b": 2}));
    assert_eq!(edges(&s), [120.0, 10.0, 230.0]);
    let hints: Vec<CornerHint> = e_layer(&s, "m").info.hints.iter().map(|h| corner_hint(h).unwrap().unwrap()).collect();
    assert_eq!(hints, [CornerHint::new("_corner.a", 2, 1)], "the hint follows its path");
    refused(&mut s, "glyph.swapShapes", json!({"glyph": "e", "layer": "m", "a": 1, "b": 1}));
    refused(&mut s, "glyph.swapShapes", json!({"glyph": "e", "layer": "m", "a": 0, "b": 3}));
}

/// PostScript hints count paths, not shapes: with a component between two paths, a stem hint on
/// the second path follows it to the front as path 0.
#[test]
fn glyph_set_shape_order_moves_stem_hints_by_path_index() {
    use glyphcraft_engine::model::Component;
    use glyphcraft_hinting::{Edge, NodeRef, PsHint, ps_hints, set_ps_hints};
    let mut s = session(&[("m", 400.0)], vec![layer("m", "m", vec![rect(0.0, 10.0), rect(200.0, 30.0)])]);
    run(&mut s, "glyph.newGlyph", json!({"name": "dot"}));
    let node = |path, n| Edge::Node(NodeRef::new(path, n));
    s.edit("component and stem", |font| {
        let mut g = font.glyph_mut("e")?;
        let l = g.layer_mut("m").unwrap();
        l.shapes.insert(1, Shape::Component(Component::new("dot", 0.0, 0.0)));
        set_ps_hints(l, &[PsHint::stem(false, node(1, 0), node(1, 1))]).unwrap();
        Ok(())
    })
    .unwrap();
    let out = run(&mut s, "glyph.setShapeOrder", json!({"glyph": "e", "layer": "m", "order": [2, 0, 1]}));
    let l = e_layer(&s, "m");
    assert!(matches!(l.shapes[2], Shape::Component(_)), "{:?}", l.shapes);
    let ps = ps_hints(&l).unwrap();
    assert_eq!(ps.len(), 1, "{:?}", l.info.hints);
    assert_eq!((ps[0].1.origin, ps[0].1.other), (node(0, 0), Some(node(0, 1))), "the stem's path is path 0 now");
    assert_eq!(ps[0].1.edges(&l).unwrap(), (200.0, 230.0));
    assert!(out.get("hintUpkeep").is_none(), "nothing is unlinked or removed: {out}");
}

/// Metrics alone: the drawing keeps its form, whether or not it fits the others, and gets the sidebearings between them.
/// Where they all have one width, that width stays and both sides share what is left.
#[test]
fn re_interpolate_metrics_leaves_the_drawing() {
    let made = |thin_width: f64, black_width: f64| {
        let mut s = two_masters();
        s.edit("setup", |font| {
            let mut e = font.glyph_mut("e")?;
            for (id, x, w, width) in [("thin", 50.0, 100.0, thin_width), ("black", 10.0, 300.0, black_width)] {
                let layer = e.layers.iter_mut().find(|l| l.id == id).unwrap();
                layer.shapes = vec![rect(x, w)];
                layer.width = width;
            }
            let own = e.layers.iter_mut().find(|l| l.id == "b").unwrap();
            own.shapes.push(rect(2.0, 3.0));
            Ok(())
        })
        .unwrap();
        run(&mut s, "layers.reInterpolate", json!({"glyph": "e", "layer": "b", "location": {"wght": 500}, "metricsOnly": true}));
        let b = e_layer(&s, "b");
        let shifted = |x: f64| vec![rect(x, 10.0), rect(x + 2.0, 3.0)];
        (b.width, b.shapes == shifted(30.0), b.shapes == shifted(125.0))
    };
    assert_eq!(made(200.0, 330.0), (75.0, true, false), "30 on the left, 35 on the right");
    assert_eq!(made(400.0, 400.0), (400.0, false, true));
}

/// A mark keeps its width of nothing and the layer its vertical metrics, and the first master is spaced from others that
/// do not fit each other.
#[test]
fn re_interpolate_metrics_of_a_mark_and_of_the_first_master() {
    let set = |black: Shape, black_width: f64, b: Vec<Shape>, b_width: f64, place: Option<f64>| {
        let mut s = two_masters();
        s.edit("setup", |font| {
            let mut e = font.glyph_mut("e")?;
            for layer in &mut e.layers {
                match layer.id.as_str() {
                    "thin" => (layer.shapes, layer.width) = (vec![rect(-150.0, 100.0)], 0.0),
                    "black" => (layer.shapes, layer.width) = (vec![black.clone()], black_width),
                    _ => {
                        (layer.shapes, layer.width, layer.info.vert_width) = (b.clone(), b_width, Some(900.0));
                        if let Some(place) = place {
                            layer.info.attrs.coordinates = PerAxis::as_read(vec![Some(place)]);
                        }
                    }
                }
            }
            Ok(())
        })
        .unwrap();
        s
    };
    let mut s = set(rect(-350.0, 300.0), 0.0, vec![rect(-30.0, 10.0)], 0.0, None);
    run(&mut s, "layers.reInterpolate", json!({"glyph": "e", "layer": "b", "location": {"wght": 500}, "metricsOnly": true}));
    let b = e_layer(&s, "b");
    assert_eq!((b.width, b.shapes, b.info.vert_width), (0.0, vec![rect(-155.0, 10.0)], Some(900.0)));

    let mut s = set(rect(10.0, 300.0), 330.0, vec![rect(40.0, 10.0), rect(42.0, 3.0)], 90.0, Some(500.0));
    run(&mut s, "layers.reInterpolate", json!({"glyph": "e", "layer": "thin", "metricsOnly": true}));
    let thin = e_layer(&s, "thin");
    assert_eq!((thin.width, thin.shapes), (230.0, vec![rect(70.0, 100.0)]), "70 on the left, 60 on the right");
}

/// A color layer becomes a version again with what is on it, and does not turn back into a color layer in a version 2
/// file, which keeps the color in the name.
#[test]
fn a_color_layer_becomes_an_ordinary_one_again() {
    use glyphcraft_engine::model::PaletteEntry;
    let mut s = two_masters();
    s.edit("setup", |font| {
        let mut e = font.glyph_mut("e")?;
        let layer = e.layers.iter_mut().find(|l| l.id == "b").unwrap();
        layer.info.name = Some("Color 1".into());
        layer.info.attrs.color_palette = Some(PaletteEntry::Index(1));
        Ok(())
    })
    .unwrap();
    let before = e_layer(&s, "b");
    run(&mut s, "layers.clearColor", json!({"glyph": "e", "layer": "b"}));
    let after = e_layer(&s, "b");
    assert!(after.is_backup_layer() && after.shapes == before.shapes);
    assert_eq!(after.info.name, None);
    refused(&mut s, "layers.clearColor", json!({"glyph": "e", "layer": "b"}));
}
