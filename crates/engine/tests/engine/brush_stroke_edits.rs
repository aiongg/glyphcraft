//! `brush.setGlyph`, `brush.decompose` and `segmentComponent.setGlyph` with undo and refused
//! targets, `attributes.setStrokeColor` and `attributes.removeStroke` with undo, and
//! `font.stems.remove` on a font with several masters.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Color, Dimension, Font, Layer, Master, Node, NodeKind, Path, Shape, ShapeAttrs};
use glyphcraft_geom::PathEl;
use glyphcraft_model::attach::{Attachment, SegmentHint, attachment};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// Runs a command that must fail and checks that the font is the very object it was.
fn refused(s: &mut Session, id: &str, p: Value) -> String {
    let before = s.doc().unwrap().font.clone();
    let e = s.execute(id, &p).err().unwrap_or_else(|| panic!("{id} {p} succeeded")).to_string();
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "{id} {p}: a refused command changed the font");
    e
}

fn undo(s: &mut Session) {
    run(s, "edit.undo", json!({}));
}

// ── Brushes and segment components ──────────────────────────────────────────────────────────────

fn lines(closed: bool, points: &[(f64, f64)]) -> Shape {
    Shape::Path(Path::new(closed, points.iter().map(|&(x, y)| Node::new(x, y, NodeKind::Line)).collect()))
}

/// `box` (a closed 400 × 400 square) is the host. `_brush.bar` and `_brush.wide` are closed bars
/// 100 and 200 units long, `_brush.two` has two closed paths, `_brush.open` none, `_segment.wave` and `_segment.peak`
/// are open paths 200 long, and `wave` is neither a segment nor a brush glyph. `lockme` is a
/// copy of `box` that is locked.
fn session() -> Session {
    use glyphcraft_engine::model::Anchor;
    let ends = |e: f64| vec![Anchor::new("start", 0.0, 0.0), Anchor::new("end", e, 0.0)];
    let bar = |len: f64| lines(true, &[(0.0, -10.0), (len, -10.0), (len, 10.0), (0.0, 10.0)]);
    let square = lines(true, &[(100.0, 0.0), (500.0, 0.0), (500.0, 400.0), (100.0, 400.0)]);
    let glyphs: [(&str, Vec<Shape>, f64, Vec<Anchor>); 9] = [
        ("box", vec![square.clone()], 600.0, vec![]),
        ("lockme", vec![square], 600.0, vec![]),
        ("_brush.bar", vec![bar(100.0)], 100.0, ends(100.0)),
        ("_brush.wide", vec![bar(200.0)], 200.0, ends(200.0)),
        ("_brush.two", vec![bar(100.0), lines(true, &[(0.0, 30.0), (100.0, 30.0), (100.0, 50.0), (0.0, 50.0)])], 100.0, ends(100.0)),
        ("_brush.open", vec![lines(false, &[(0.0, 0.0), (100.0, 0.0)])], 100.0, ends(100.0)),
        ("_segment.wave", vec![lines(false, &[(0.0, 0.0), (100.0, 30.0), (200.0, 0.0)])], 200.0, ends(200.0)),
        ("_segment.peak", vec![lines(false, &[(0.0, 0.0), (100.0, 60.0), (200.0, 0.0)])], 200.0, ends(200.0)),
        ("wave", vec![lines(false, &[(0.0, 0.0), (100.0, 30.0), (200.0, 0.0)])], 200.0, vec![]),
    ];
    let mut font = Font::new("Strokes");
    for (name, shapes, width, anchors) in glyphs {
        font.add_glyph(name, Vec::new(), width).unwrap();
        let mut g = font.glyph_mut(name).unwrap();
        let l = g.layer_mut("m01").unwrap();
        l.shapes = shapes;
        l.width = width;
        l.anchors = anchors;
    }
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    s
}

fn attachments(s: &Session, glyph: &str) -> Vec<Attachment> {
    let layer = s.font().unwrap().glyph(glyph).unwrap().layer("m01").unwrap();
    layer.info.hints.iter().map(|h| attachment(h).unwrap().unwrap()).collect()
}

fn closed_paths(s: &Session, glyph: &str) -> usize {
    s.font().unwrap().outline(glyph, "m01").unwrap().elements().iter().filter(|e| matches!(e, PathEl::ClosePath)).count()
}

#[test]
fn brush_set_glyph_swaps_the_brush_keeps_the_segment_and_is_one_undo_step() {
    let mut s = session();
    run(&mut s, "brush.add", json!({"glyph": "box", "segments": [[0, 1], [0, 2]], "brush": "_brush.bar"}));
    let before = s.doc().unwrap().font.clone();
    let r = run(&mut s, "brush.setGlyph", json!({"glyph": "box", "brushes": [1], "brush": "_brush.wide"}));
    assert_eq!(r["brushes"], json!([1]));
    assert_eq!(r["selection"]["brushes"], json!([1]));
    assert_eq!(
        attachments(&s, "box"),
        [Attachment::Brush(SegmentHint::new("_brush.bar", 0, 0)), Attachment::Brush(SegmentHint::new("_brush.wide", 0, 1))],
        "the second brush has the new glyph on the same segment, the first is as it was"
    );
    undo(&mut s);
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "one undo gives back the very font");

    // Both brushes at once, and a brush glyph that is the one it has already.
    let r = run(&mut s, "brush.setGlyph", json!({"glyph": "box", "brushes": [0, 1], "brush": "_brush.wide"}));
    assert_eq!(r["brushes"], json!([0, 1]));
    assert!(attachments(&s, "box").iter().all(|a| matches!(a, Attachment::Brush(h) if h.name == "_brush.wide")));
}

#[test]
fn brush_set_glyph_refuses_a_missing_glyph_and_targets_that_are_not_brushes() {
    let mut s = session();
    run(&mut s, "brush.add", json!({"glyph": "box", "segments": [[0, 1]], "brush": "_brush.bar"}));
    run(&mut s, "segmentComponent.add", json!({"glyph": "box", "segments": [[0, 2]], "segmentGlyph": "_segment.wave"}));
    let p = |extra: Value| {
        let mut base = json!({"glyph": "box", "brushes": [0], "brush": "_brush.wide"});
        base.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        base
    };
    let e = refused(&mut s, "brush.setGlyph", p(json!({"brush": "_brush.missing"})));
    assert!(e.contains("_brush.missing"), "{e}");
    let e = refused(&mut s, "brush.setGlyph", p(json!({"brush": "wave"})));
    assert!(e.contains("not a brush glyph"), "{e}");
    let e = refused(&mut s, "brush.setGlyph", p(json!({"brush": "_segment.wave"})));
    assert!(e.contains("not a brush glyph"), "{e}");
    refused(&mut s, "brush.setGlyph", p(json!({"brushes": [7]})));
    let e = refused(&mut s, "brush.setGlyph", p(json!({"brushes": [1]})));
    assert!(e.contains("not a brush"), "hint 1 is a segment component: {e}");
    refused(&mut s, "brush.setGlyph", p(json!({"brushes": []})));
    refused(&mut s, "brush.setGlyph", p(json!({"glyph": "nothing"})));
    refused(&mut s, "brush.setGlyph", p(json!({"layer": "missing"})));
    refused(&mut s, "brush.setGlyph", json!({"glyph": "box", "brush": "_brush.wide"}));
    refused(&mut s, "brush.setGlyph", json!({"glyph": "box", "brushes": [0]}));
}

#[test]
fn a_locked_glyph_keeps_its_attachments() {
    let mut s = session();
    run(&mut s, "brush.add", json!({"glyph": "lockme", "segments": [[0, 1]], "brush": "_brush.bar"}));
    run(&mut s, "segmentComponent.add", json!({"glyph": "lockme", "segments": [[0, 2]], "segmentGlyph": "_segment.wave"}));
    s.edit("lock", |f| {
        f.glyph_mut("lockme")?.info.locked = true;
        Ok(())
    })
    .unwrap();
    refused(&mut s, "brush.setGlyph", json!({"glyph": "lockme", "brushes": [0], "brush": "_brush.wide"}));
    refused(&mut s, "segmentComponent.setGlyph", json!({"glyph": "lockme", "segmentComponents": [1], "segmentGlyph": "_segment.peak"}));
    refused(&mut s, "brush.decompose", json!({"glyph": "lockme"}));
}

#[test]
fn brush_decompose_adds_the_drawn_outline_and_removes_the_brush() {
    let mut s = session();
    run(&mut s, "brush.add", json!({"glyph": "box", "segments": [[0, 1], [0, 3]], "brush": "_brush.bar"}));
    let before = s.doc().unwrap().font.clone();
    assert_eq!(closed_paths(&s, "box"), 3, "the host square and one drawn bar for each brush");

    // One of two brushes: its bar becomes a path of its own, the host square stays.
    let r = run(&mut s, "brush.decompose", json!({"glyph": "box", "brushes": [0]}));
    assert_eq!(r["decomposed"], json!(1));
    let layer = s.font().unwrap().glyph("box").unwrap().layer("m01").unwrap().clone();
    assert_eq!(layer.shapes.len(), 2, "the host path and the new one");
    assert_eq!(attachments(&s, "box").len(), 1, "the other brush stays");
    assert_eq!(closed_paths(&s, "box"), 3, "what is drawn is the same");
    let Shape::Path(host) = &layer.shapes[0] else { panic!("not a path") };
    assert_eq!(host.nodes.len(), 4, "the host path has the nodes it had");
    let Shape::Path(bar) = &layer.shapes[1] else { panic!("not a path") };
    assert!(bar.closed);
    let (x0, x1) = bar.nodes.iter().fold((f64::MAX, f64::MIN), |(a, b), n| (a.min(n.x), b.max(n.x)));
    assert_eq!((x0, x1), (100.0, 500.0), "the bar is stretched along the bottom edge from its start to its end node");

    let r = run(&mut s, "brush.decompose", json!({"glyph": "box"}));
    assert_eq!(r["decomposed"], json!(1), "without a list, every remaining brush");
    assert!(attachments(&s, "box").is_empty());
    assert_eq!(s.font().unwrap().glyph("box").unwrap().layer("m01").unwrap().shapes.len(), 3);
    undo(&mut s);
    undo(&mut s);
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "each decompose is one undo step");
}

#[test]
fn brush_decompose_refuses_a_brush_it_cannot_fit_and_changes_nothing() {
    let mut s = session();
    run(&mut s, "brush.add", json!({"glyph": "box", "segments": [[0, 1], [0, 2]], "brush": "_brush.bar"}));
    run(&mut s, "brush.setGlyph", json!({"glyph": "box", "brushes": [1], "brush": "_brush.open"}));
    let e = refused(&mut s, "brush.decompose", json!({"glyph": "box"}));
    assert!(e.contains("closed path"), "a brush glyph without a closed path: {e}");
    assert_eq!(attachments(&s, "box").len(), 2);
    // The good brush alone can be decomposed.
    assert_eq!(run(&mut s, "brush.decompose", json!({"glyph": "box", "brushes": [0]}))["decomposed"], json!(1));

    // A brush whose glyph was deleted afterwards.
    let mut s = session();
    run(&mut s, "brush.add", json!({"glyph": "box", "segments": [[0, 1]], "brush": "_brush.bar"}));
    s.edit("delete", |f| {
        f.glyphs = glyphcraft_engine::model::GlyphTable::from_glyphs(f.glyphs.iter().filter(|g| g.name != "_brush.bar").cloned().collect());
        Ok(())
    })
    .unwrap();
    refused(&mut s, "brush.decompose", json!({"glyph": "box"}));
    refused(&mut s, "brush.decompose", json!({"glyph": "box", "brushes": [4]}));
    refused(&mut s, "brush.decompose", json!({"glyph": "wave"}));
    refused(&mut s, "brush.decompose", json!({"glyph": "nothing"}));
}

#[test]
fn segment_component_set_glyph_swaps_one_glyph_and_refuses_what_is_not_a_segment_glyph() {
    let mut s = session();
    run(&mut s, "segmentComponent.add", json!({"glyph": "box", "segments": [[0, 1], [0, 2], [0, 3]], "segmentGlyph": "_segment.wave"}));
    run(&mut s, "brush.add", json!({"glyph": "box", "segments": [[0, 0]], "brush": "_brush.bar"}));
    let before = s.doc().unwrap().font.clone();
    let r = run(&mut s, "segmentComponent.setGlyph", json!({"glyph": "box", "segmentComponents": [0, 2], "segmentGlyph": "_segment.peak"}));
    assert_eq!(r["segmentComponents"], json!([0, 2]));
    let names: Vec<String> = attachments(&s, "box")
        .into_iter()
        .map(|a| match a {
            Attachment::Segment(h) | Attachment::Brush(h) => h.name,
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(names, ["_segment.peak", "_segment.wave", "_segment.peak", "_brush.bar"]);
    undo(&mut s);
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "one undo gives back the very font");

    let p = |extra: Value| {
        let mut base = json!({"glyph": "box", "segmentComponents": [0], "segmentGlyph": "_segment.peak"});
        base.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        base
    };
    let e = refused(&mut s, "segmentComponent.setGlyph", p(json!({"segmentGlyph": "_segment.missing"})));
    assert!(e.contains("_segment.missing"), "{e}");
    let e = refused(&mut s, "segmentComponent.setGlyph", p(json!({"segmentGlyph": "wave"})));
    assert!(e.contains("not a segment glyph"), "{e}");
    let e = refused(&mut s, "segmentComponent.setGlyph", p(json!({"segmentGlyph": "_brush.bar"})));
    assert!(e.contains("not a segment glyph"), "{e}");
    let e = refused(&mut s, "segmentComponent.setGlyph", p(json!({"segmentComponents": [3]})));
    assert!(e.contains("not a segment component"), "hint 3 is a brush: {e}");
    refused(&mut s, "segmentComponent.setGlyph", p(json!({"segmentComponents": [9]})));
    refused(&mut s, "segmentComponent.setGlyph", p(json!({"segmentComponents": []})));
    refused(&mut s, "segmentComponent.setGlyph", p(json!({"glyph": "nothing"})));
    refused(&mut s, "segmentComponent.setGlyph", json!({"glyph": "box", "segmentGlyph": "_segment.peak"}));
}

// ── Stroke colour and Remove Stroke ─────────────────────────────────────────────────────────────

const RED: Color = Color::Rgba([1.0, 0.0, 0.0, 1.0]);

fn rectangle() -> Value {
    json!([{"x": 0, "y": 0}, {"x": 100, "y": 0}, {"x": 100, "y": 200}, {"x": 0, "y": 200}])
}

/// `A` with a full-colour layer `color` of three rectangles, and a rectangle on its master layer.
fn colour_session() -> Session {
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rectangle()}));
    s.edit("Add Color Layer", |font| {
        let mut g = font.glyph_mut("A")?;
        let mut l = Layer::new("m01", 600.0);
        l.id = "color".into();
        l.info.attrs.full_color = true;
        g.layers.push(l);
        Ok(())
    })
    .unwrap();
    for _ in 0..3 {
        run(&mut s, "path.addPath", json!({"glyph": "A", "layer": "color", "nodes": rectangle()}));
    }
    s
}

fn attrs(s: &Session, shape: usize) -> ShapeAttrs {
    let glyph = s.font().unwrap().glyph("A").unwrap();
    match &glyph.layers.iter().find(|l| l.id == "color").unwrap().shapes[shape] {
        Shape::Path(p) => p.info.attrs.clone(),
        other => panic!("not a path: {other:?}"),
    }
}

fn on(shapes: Option<&[usize]>, extra: Value) -> Value {
    let mut p = json!({"glyph": "A", "layer": "color"});
    if let Some(shapes) = shapes {
        p["shapes"] = json!(shapes);
    }
    p.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    p
}

#[test]
fn stroke_color_and_remove_stroke_reach_the_listed_paths_and_undo() {
    let mut s = colour_session();
    let start = s.doc().unwrap().font.clone();

    // Without `shapes` every path of the layer changes; a colour with alpha keeps it.
    let r = run(&mut s, "attributes.setStrokeColor", on(None, json!({"color": "#336699cc"})));
    assert_eq!(r["shapes"], json!([0, 1, 2]), "{r}");
    let want = Color::Rgba([51.0 / 255.0, 102.0 / 255.0, 153.0 / 255.0, 204.0 / 255.0]);
    for i in 0..3 {
        assert_eq!(attrs(&s, i).stroke_color, Some(want), "path {i}");
    }
    let after_color = s.doc().unwrap().font.clone();

    run(&mut s, "attributes.setStrokeWidth", on(Some(&[0, 1]), json!({"width": 12})));
    run(&mut s, "attributes.setStrokeColor", on(Some(&[1]), json!({"color": "#ff0000"})));
    assert_eq!(attrs(&s, 1).stroke_color, Some(RED), "an RRGGBB colour is opaque");
    assert_eq!(attrs(&s, 0).stroke_color, Some(want), "the other paths keep theirs");

    // Remove Stroke: width 0 and a fully transparent colour, on the listed paths only.
    let r = run(&mut s, "attributes.removeStroke", on(Some(&[0, 1]), json!({})));
    assert_eq!(r["shapes"], json!([0, 1]));
    for i in [0, 1] {
        let a = attrs(&s, i);
        assert_eq!((a.stroke_width, a.stroke_color), (Some(Dimension::Number(0.0)), Some(Color::Rgba([0.0; 4]))), "path {i}");
    }
    assert_eq!(attrs(&s, 2).stroke_color, Some(want), "path 2 is not listed");
    assert_eq!(attrs(&s, 2).stroke_width, None);
    // Removing a stroke that is already removed changes nothing visible and is not an error.
    run(&mut s, "attributes.removeStroke", on(Some(&[0]), json!({})));
    assert_eq!(attrs(&s, 0).stroke_width, Some(Dimension::Number(0.0)));

    // Every command that changed the font was one undo step (the second Remove Stroke changed
    // nothing, so it made none); the font is the very one it was.
    undo(&mut s);
    assert_eq!(attrs(&s, 0).stroke_width, Some(Dimension::Number(12.0)));
    assert_eq!(attrs(&s, 1).stroke_color, Some(RED));
    undo(&mut s);
    undo(&mut s);
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &after_color));
    undo(&mut s);
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &start));
    assert_eq!((attrs(&s, 0).stroke_color, attrs(&s, 0).stroke_width), (None, None));
}

#[test]
fn stroke_commands_refuse_bad_targets_and_colours() {
    let mut s = colour_session();
    for bad in [json!("#F00"), json!("red"), json!("#GG0000"), json!("#FF0000FF00"), json!(12), json!(null), json!([1, 0, 0, 1])] {
        refused(&mut s, "attributes.setStrokeColor", on(Some(&[0]), json!({"color": bad})));
    }
    refused(&mut s, "attributes.setStrokeColor", on(Some(&[0]), json!({})));
    refused(&mut s, "attributes.setStrokeColor", on(Some(&[9]), json!({"color": "#ff0000"})));
    refused(&mut s, "attributes.removeStroke", on(Some(&[9]), json!({})));
    refused(&mut s, "attributes.removeStroke", on(Some(&[0, 0, 9]), json!({})));
    for id in ["attributes.setStrokeColor", "attributes.removeStroke"] {
        let color = json!({"color": "#ff0000"});
        refused(&mut s, id, json!({"glyph": "nothing", "layer": "color", "color": color["color"]}));
        refused(&mut s, id, json!({"glyph": "A", "layer": "missing", "color": color["color"]}));
        refused(&mut s, id, json!({"glyph": "A", "layer": "m01", "color": color["color"]}));
    }
    for i in 0..3 {
        assert_eq!(attrs(&s, i).stroke_color, None);
    }
}

// ── Remove Stem ─────────────────────────────────────────────────────────────────────────────────

fn stem_session() -> Session {
    let mut s = Session::with_document();
    s.edit("second master", |f| {
        let mut m: Master = f.default_master()?.clone();
        m.id = "m02".into();
        m.name = "Bold".into();
        Arc::make_mut(&mut f.masters).push(m);
        Ok(())
    })
    .unwrap();
    for (name, orientation, m1, m2) in [("Stem", "vertical", 80, 140), ("Bar", "horizontal", 20, 30), ("Serif", "vertical", 10, 12)] {
        run(&mut s, "font.stems.add", json!({"name": name, "orientation": orientation, "values": {"m01": m1, "m02": m2}}));
    }
    s
}

fn stem_names(s: &Session) -> Vec<String> {
    s.font().unwrap().stems.iter().map(|d| d.name.clone()).collect()
}

fn widths(s: &Session, master: usize) -> Vec<f64> {
    let font = s.font().unwrap();
    font.masters[master].stem_values.in_order(&font.stems).into_owned()
}

#[test]
fn removing_a_stem_takes_its_width_out_of_every_master_and_is_one_undo_step() {
    let mut s = stem_session();
    assert_eq!((widths(&s, 0), widths(&s, 1)), (vec![80.0, 20.0, 10.0], vec![140.0, 30.0, 12.0]));
    let glyphs = serde_json::to_value(&s.font().unwrap().glyphs).unwrap();
    let before = s.doc().unwrap().font.clone();

    // By name, in the middle of the list: the stems after it move up in every master.
    let r = run(&mut s, "font.stems.remove", json!({"stem": "Bar"}));
    assert_eq!(
        (r["removed"]["index"].as_u64(), r["removed"]["name"].as_str(), r["removed"]["orientation"].as_str()),
        (Some(1), Some("Bar"), Some("horizontal"))
    );
    assert_eq!(r["stems"], json!(2));
    assert_eq!(stem_names(&s), ["Stem", "Serif"]);
    assert_eq!((widths(&s, 0), widths(&s, 1)), (vec![80.0, 10.0], vec![140.0, 12.0]), "Serif keeps its own widths");
    assert_eq!(serde_json::to_value(&s.font().unwrap().glyphs).unwrap(), glyphs, "no glyph and no hint changes: nothing refers to a stem definition");
    undo(&mut s);
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "one undo gives back the very font");

    // By index, then the last one, then the stems list is empty.
    run(&mut s, "font.stems.remove", json!({"stem": 0}));
    assert_eq!((stem_names(&s), widths(&s, 1)), (vec!["Bar".to_string(), "Serif".to_string()], vec![30.0, 12.0]));
    run(&mut s, "font.stems.remove", json!({"stem": 1}));
    let r = run(&mut s, "font.stems.remove", json!({"stem": "Bar"}));
    assert_eq!(r["stems"], json!(0));
    assert!(stem_names(&s).is_empty());
    assert!(widths(&s, 0).is_empty() && widths(&s, 1).is_empty());
    let listed = run(&mut s, "font.stems.list", json!({"master": "m02"}));
    assert_eq!(listed["stems"], json!([]));
}

#[test]
fn removing_a_stem_that_is_not_there_is_refused() {
    let mut s = stem_session();
    for p in [
        json!({"stem": 3}),
        json!({"stem": "Nothing"}),
        json!({"stem": -1}),
        json!({"stem": 1.5}),
        json!({"stem": ""}),
        json!({"stem": null}),
        json!({"stem": ["Bar"]}),
        json!({}),
    ] {
        refused(&mut s, "font.stems.remove", p);
    }
    assert_eq!(stem_names(&s), ["Stem", "Bar", "Serif"]);
    // A font without stems has nothing to remove.
    let mut empty = Session::with_document();
    refused(&mut empty, "font.stems.remove", json!({"stem": 0}));
    refused(&mut empty, "font.stems.remove", json!({"stem": "Stem"}));
}
