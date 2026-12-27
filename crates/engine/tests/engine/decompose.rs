//! Decomposition and Component from Selection (M6.6): `glyph.decomposeGlyph`,
//! `glyph.decomposeGlyphForAllMasters`, `component.decompose`, `cornerComponent.decompose`,
//! `glyph.componentFromSelection`.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_compile::Options;
use glyphcraft_compile::var::{VariableOptions, compile_variable};
use glyphcraft_components::propagate::effective_anchors;
use glyphcraft_engine::Session;
use glyphcraft_engine::model::corner::{self, CornerHint, CornerTarget};
use glyphcraft_engine::model::{
    Anchor, Component, ComponentInfo, ComponentInfoBox, Dimension, Font, Glyph, GlyphInfo, GlyphInfoBox, Layer, LayerAttrs, LayerInfo, LayerInfoBox,
    Node, NodeKind, PartProperty, Path, Shape, SmartPole, SmartValue, Snippet,
};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn layer<'f>(f: &'f Font, glyph: &str, id: &str) -> &'f Layer {
    f.glyph(glyph).unwrap().layers.iter().find(|l| l.id == id).unwrap()
}

/// The bounding box of a path.
fn bbox(shape: &Shape) -> (f64, f64, f64, f64) {
    let Shape::Path(p) = shape else { panic!("not a path: {shape:?}") };
    p.nodes.iter().fold((f64::MAX, f64::MAX, f64::MIN, f64::MIN), |(x0, y0, x1, y1), n| (x0.min(n.x), y0.min(n.y), x1.max(n.x), y1.max(n.y)))
}

/// The shape each corner hint of `l` sits on.
fn corner_shapes(l: &Layer) -> Vec<usize> {
    l.info
        .hints
        .iter()
        .map(|h| match corner::corner_hint(h).unwrap().unwrap().target {
            CornerTarget::Node { shape, .. } => shape,
            other => panic!("{other:?}"),
        })
        .collect()
}

fn master_layer(width: f64, shapes: Vec<Shape>) -> Layer {
    let mut l = Layer::new("m01", width);
    l.shapes = shapes;
    l
}

fn new_glyph(f: &mut Font, name: &str, l: Layer) {
    let mut g = Glyph::new(name);
    g.layers.push(l);
    f.glyphs.push(g);
}

/// `A` (box 20–580 × 0–700, `top` (300, 700), `bottom` (300, 0)), `acutecomb` (`_top` (0, 500),
/// `top` (0, 720)), `Aacute` = `A` + `acutecomb` at (300, 200), and `Aacute.alt` = `Aacute` at
/// (100, 0) followed by a small square that carries a corner hint.
fn composites() -> Session {
    let mut s = Session::with_document();
    s.edit("fixture", |f| {
        {
            let mut a = f.glyph_mut("A").unwrap();
            let l = &mut a.layers[0];
            l.shapes.push(Shape::Path(Path::rect(20.0, 0.0, 580.0, 700.0)));
            l.anchors = vec![Anchor::new("top", 300.0, 700.0), Anchor::new("bottom", 300.0, 0.0)];
        }
        let mut acute = master_layer(0.0, vec![Shape::Path(Path::rect(-50.0, 520.0, 50.0, 620.0))]);
        acute.anchors = vec![Anchor::new("_top", 0.0, 500.0), Anchor::new("top", 0.0, 720.0)];
        new_glyph(f, "acutecomb", acute);
        let aacute =
            master_layer(600.0, vec![Shape::Component(Component::new("A", 0.0, 0.0)), Shape::Component(Component::new("acutecomb", 300.0, 200.0))]);
        new_glyph(f, "Aacute", aacute);
        let mut alt =
            master_layer(800.0, vec![Shape::Component(Component::new("Aacute", 100.0, 0.0)), Shape::Path(Path::rect(0.0, -100.0, 10.0, -90.0))]);
        alt.info.hints = vec![CornerHint::new("_corner.one", 1, 0).to_hint()];
        new_glyph(f, "Aacute.alt", alt);
        Ok(())
    })
    .unwrap();
    s
}

#[test]
fn decompose_glyph_replaces_nested_components_by_paths_and_brings_their_anchors() {
    let mut s = composites();
    let r = run(&mut s, "glyph.decomposeGlyph", json!({"glyph": "Aacute.alt"}));
    assert_eq!(r["glyphs"], json!(["Aacute.alt"]));
    assert_eq!(r["anchorsAdded"], json!(2));
    let l = layer(s.font().unwrap(), "Aacute.alt", "m01");
    let boxes: Vec<_> = l.shapes.iter().map(bbox).collect();
    assert_eq!(boxes, [(120.0, 0.0, 680.0, 700.0), (350.0, 720.0, 450.0, 820.0), (0.0, -100.0, 10.0, -90.0)], "the paths of A and the acute, moved");
    let mut anchors: Vec<(String, f64, f64)> = l.anchors.iter().map(|a| (a.name.clone(), a.x, a.y)).collect();
    anchors.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(anchors, [("bottom".to_string(), 400.0, 0.0), ("top".to_string(), 400.0, 920.0)], "the propagated anchors");
    assert_eq!(corner_shapes(l), [2], "the hint follows its square to its new index");
}

#[test]
fn decompose_keeps_nested_components_and_adds_no_anchors() {
    let mut s = composites();
    let r = run(&mut s, "component.decompose", json!({"glyph": "Aacute.alt", "components": [0]}));
    assert_eq!(r["selection"]["shapes"], json!([0, 1]));
    let l = layer(s.font().unwrap(), "Aacute.alt", "m01");
    let placed: Vec<(String, [f64; 6])> = l.shapes[..2]
        .iter()
        .map(|sh| match sh {
            Shape::Component(c) => (c.glyph.clone(), c.affine().as_coeffs()),
            other => panic!("not a component: {other:?}"),
        })
        .collect();
    assert_eq!(placed, [("A".to_string(), [1.0, 0.0, 0.0, 1.0, 100.0, 0.0]), ("acutecomb".to_string(), [1.0, 0.0, 0.0, 1.0, 400.0, 200.0])]);
    assert_eq!(bbox(&l.shapes[2]), (0.0, -100.0, 10.0, -90.0));
    assert!(l.anchors.is_empty(), "one level adds no anchors");
    assert_eq!(corner_shapes(l), [2]);
}

/// `reversePaths` on a component turns its paths round, a component left inside takes it on, and two reversals cancel. A
/// mirrored component's paths keep their direction on their own, so reversed they run the other way.
#[test]
fn a_reversed_component_decomposes_to_turned_paths() {
    let mut s = composites();
    let reverse = |s: &mut Session, glyph: &'static str, shape: usize| {
        s.edit("reverse", |f| {
            let mut g = f.glyph_mut(glyph)?;
            let Shape::Component(c) = &mut g.layers[0].shapes[shape] else { panic!("shape {shape} of {glyph} is not a component") };
            c.info.attrs.reverse_paths = true;
            Ok(())
        })
        .unwrap();
    };
    let area = |shape: &Shape| {
        let Shape::Path(p) = shape else { panic!("not a path: {shape:?}") };
        let next = p.nodes.iter().cycle().skip(1);
        p.nodes.iter().zip(next).map(|(a, b)| a.x * b.y - b.x * a.y).sum::<f64>() / 2.0
    };
    let areas = |s: &Session, glyph: &str| layer(s.font().unwrap(), glyph, "m01").shapes.iter().map(area).collect::<Vec<_>>();
    // `Aacute` reverses its accent, `Aacute.alt` the whole of `Aacute`.
    reverse(&mut s, "Aacute", 1);
    reverse(&mut s, "Aacute.alt", 0);
    run(&mut s, "component.decompose", json!({"glyph": "Aacute.alt", "components": [0]}));
    let flags: Vec<bool> =
        layer(s.font().unwrap(), "Aacute.alt", "m01").shapes[..2].iter().map(|sh| matches!(sh, Shape::Component(c) if c.is_reversed())).collect();
    assert_eq!(flags, [true, false], "A takes the reversal on, the accent's own cancels it");
    run(&mut s, "glyph.decomposeGlyph", json!({"glyph": "Aacute.alt"}));
    let two_steps = areas(&s, "Aacute.alt");
    assert_eq!(two_steps, [-392_000.0, 10_000.0, 100.0]);
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "glyph.decomposeGlyph", json!({"glyph": "Aacute.alt"}));
    assert_eq!(areas(&s, "Aacute.alt"), two_steps, "in one step the same");
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "component.flatten", json!({"glyph": "Aacute.alt"}));
    run(&mut s, "glyph.decomposeGlyph", json!({"glyph": "Aacute.alt"}));
    assert_eq!(areas(&s, "Aacute.alt"), two_steps, "and through the components of the innermost glyphs");

    // The attribute stays through a copy and a new base glyph.
    let copied = run(&mut s, "edit.copy", json!({"glyph": "Aacute", "shapes": [1]}));
    run(&mut s, "edit.paste", json!({"glyph": "B", "json": copied["json"]}));
    run(&mut s, "component.setBaseGlyph", json!({"glyph": "B", "component": 0, "base": "A"}));
    run(&mut s, "component.setTransform", json!({"glyph": "B", "component": 0, "scaleX": -100}));
    run(&mut s, "component.decompose", json!({"glyph": "B"}));
    assert_eq!(areas(&s, "B"), [-392_000.0]);
}

/// A component counts no paths and its decomposition adds some: a stem hint on the path after it
/// is renumbered by paths, a corner by shapes, and the session's hint upkeep leaves both alone.
#[test]
fn decompose_renumbers_a_stem_hint_on_the_path_after_the_component() {
    use glyphcraft_hinting::{Edge, NodeRef, PsHint, ps_hints, set_ps_hints};
    let mut s = composites();
    s.edit("stem", |f| {
        let mut g = f.glyph_mut("Aacute.alt")?;
        let l = g.layer_mut("m01").unwrap();
        let node = |n| Edge::Node(NodeRef::new(0, n));
        set_ps_hints(l, &[PsHint::stem(true, node(0), node(3))]).unwrap();
        Ok(())
    })
    .unwrap();
    run(&mut s, "glyph.decomposeGlyph", json!({"glyph": "Aacute.alt"}));
    let l = layer(s.font().unwrap(), "Aacute.alt", "m01");
    let ps: Vec<PsHint> = ps_hints(l).unwrap().into_iter().map(|(_, h)| h).collect();
    let node = |n| Edge::Node(NodeRef::new(2, n));
    assert_eq!((ps[0].origin, ps[0].other), (node(0), Some(node(3))), "A and acutecomb draw paths 0 and 1");
    let corners: Vec<CornerTarget> = l.info.hints.iter().filter_map(|h| corner::corner_hint(h).unwrap()).map(|c| c.target).collect();
    assert_eq!(corners, [CornerTarget::Node { shape: 2, node: 0 }]);
}

/// Locks a component as a source file may: `component.lock` refuses one that is aligned automatically.
fn lock(s: &mut Session, glyph: &'static str, component: usize) {
    s.edit("lock", |f| {
        let mut g = f.glyph_mut(glyph)?;
        let Shape::Component(c) = &mut g.layers[0].shapes[component] else { panic!("shape {component} of {glyph} is not a component") };
        c.info.locked = true;
        Ok(())
    })
    .unwrap();
}

/// The components of a glyph's first master layer: shape index, base glyph and lock.
fn components<'s>(s: &'s Session, glyph: &str) -> Vec<(usize, &'s str, bool)> {
    let of = |(i, sh): (usize, &'s Shape)| match sh {
        Shape::Component(c) => Some((i, c.glyph.as_str(), c.info.locked)),
        _ => None,
    };
    layer(s.font().unwrap(), glyph, "m01").shapes.iter().enumerate().filter_map(of).collect()
}

/// `Aacute.alt` is `Aacute` (which nests `A` and the acute), a square, and a locked `acutecomb`; `Aacute`'s own acute is
/// placed by hand and locked too.
fn locked_composites() -> Session {
    let mut s = composites();
    s.edit("locks", |f| {
        let held = |x: f64, y: f64| {
            let mut c = Component::new("acutecomb", x, y);
            c.info.locked = true;
            Shape::Component(c)
        };
        f.glyph_mut("Aacute")?.layers[0].shapes[1] = held(300.0, 200.0);
        f.glyph_mut("Aacute.alt")?.layers[0].shapes.push(held(700.0, 200.0));
        Ok(())
    })
    .unwrap();
    s
}

#[test]
fn a_locked_component_named_by_index_is_refused_and_nothing_changes() {
    let mut s = locked_composites();
    let before = s.doc().unwrap().font.clone();
    for p in [
        json!({"glyph": "Aacute.alt", "components": [2]}),
        json!({"glyph": "Aacute.alt", "shapes": [2]}),
        json!({"glyph": "Aacute.alt", "components": [0, 2]}),
    ] {
        let e = s.execute("component.decompose", &p).unwrap_err().to_string();
        assert!(e.contains("component 2 is locked"), "{p}: {e}");
        assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "{p} changed the font");
    }
    // The free one beside it can be named, and what it brings in is not locked.
    let r = run(&mut s, "component.decompose", json!({"glyph": "Aacute.alt", "components": [0]}));
    assert_eq!((&r["decomposed"], r.get("skipped")), (&json!(1), None), "{r}");
    assert_eq!(components(&s, "Aacute.alt"), [(0, "A", false), (1, "acutecomb", false), (3, "acutecomb", true)]);
}

/// The entry gives the component's index after the command, which is the one `component.unlock` takes.
#[test]
fn decomposing_a_whole_layer_leaves_and_lists_its_locked_component() {
    let entry = |i: usize| json!([{"glyph": "Aacute.alt", "layer": "m01", "component": i, "reason": "the component is locked"}]);
    let mut s = locked_composites();
    let r = run(&mut s, "component.decompose", json!({"glyph": "Aacute.alt"}));
    assert_eq!((&r["decomposed"], &r["skipped"], &r["selection"]["shapes"]), (&json!(1), &entry(3), &json!([0, 1])), "{r}");
    assert_eq!(components(&s, "Aacute.alt"), [(0, "A", false), (1, "acutecomb", false), (3, "acutecomb", true)]);

    // Decompose Glyph goes down through the lock inside `Aacute` and stops at the one on the layer itself.
    let mut s = locked_composites();
    let r = run(&mut s, "glyph.decomposeGlyph", json!({"glyph": "Aacute.alt"}));
    assert_eq!((&r["glyphs"], &r["skipped"]), (&json!(["Aacute.alt"]), &entry(3)), "{r}");
    assert_eq!(components(&s, "Aacute.alt"), [(3, "acutecomb", true)]);
    let l = layer(s.font().unwrap(), "Aacute.alt", "m01");
    let boxes: Vec<_> = l.shapes[..3].iter().map(bbox).collect();
    assert_eq!(boxes, [(120.0, 0.0, 680.0, 700.0), (350.0, 720.0, 450.0, 820.0), (0.0, -100.0, 10.0, -90.0)]);
    assert_eq!(corner_shapes(l), [2], "the hint stays on its square");
    let mut names: Vec<(&str, f64, f64)> = l.anchors.iter().map(|a| (a.name.as_str(), a.x, a.y)).collect();
    names.sort_by(|a, b| a.0.cmp(b.0));
    assert_eq!(names, [("bottom", 400.0, 0.0), ("top", 700.0, 920.0)], "every anchor the glyph had, that of the locked accent too");
    run(&mut s, "component.unlock", json!({"glyph": "Aacute.alt", "components": [3]}));
    run(&mut s, "glyph.decomposeGlyph", json!({"glyph": "Aacute.alt"}));
    assert!(components(&s, "Aacute.alt").is_empty());
}

#[test]
fn a_run_over_many_glyphs_leaves_and_lists_the_locked_components() {
    for id in ["glyph.decomposeGlyph", "glyph.decomposeGlyphForAllMasters"] {
        let mut s = locked_composites();
        lock(&mut s, "Aacute", 0);
        let steps = s.doc().unwrap().history.undo.len();
        let r = run(&mut s, id, json!({"glyphs": ["Aacute", "Aacute.alt"]}));
        assert_eq!(r["glyphs"], json!(["Aacute.alt"]), "{id}: only the glyph that changed: {r}");
        let listed: Vec<(&str, u64)> =
            r["skipped"].as_array().unwrap().iter().map(|v| (v["glyph"].as_str().unwrap(), v["component"].as_u64().unwrap())).collect();
        assert_eq!(listed, [("Aacute", 0), ("Aacute", 1), ("Aacute.alt", 3)], "{id}: {r}");
        assert_eq!(components(&s, "Aacute"), [(0, "A", true), (1, "acutecomb", true)], "{id}");
        assert_eq!(s.doc().unwrap().history.undo.len(), steps + 1, "{id}: one undo step");
    }
}

#[test]
fn a_layer_whose_components_are_all_locked_is_left_without_an_undo_step() {
    let mut s = locked_composites();
    lock(&mut s, "Aacute", 0);
    let before = s.doc().unwrap().font.clone();
    let steps = s.doc().unwrap().history.undo.len();
    for (id, p) in [
        ("component.decompose", json!({"glyph": "Aacute"})),
        ("glyph.decomposeGlyph", json!({"glyph": "Aacute"})),
        ("glyph.decomposeGlyph", json!({"glyphs": ["Aacute"]})),
        ("glyph.decomposeGlyphForAllMasters", json!({"glyph": "Aacute"})),
    ] {
        let r = run(&mut s, id, p);
        assert_eq!(r["skipped"].as_array().unwrap().len(), 2, "{id}: {r}");
        assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "{id} changed the font");
        assert_eq!(s.doc().unwrap().history.undo.len(), steps, "{id} made an undo step");
    }
}

/// `_part.bar`, a smart glyph whose Width runs from 100 (its master layer, a 100 × 100 square)
/// to 300 (a pole layer, 300 × 100), and `user` with a component of it at (50, 0), Width 200.
fn smart_session() -> Session {
    let mut s = Session::with_document();
    s.edit("fixture", |f| {
        let mut part = Glyph::new("_part.bar");
        part.info = GlyphInfoBox::new(GlyphInfo {
            parts: vec![PartProperty {
                name: "Width".into(),
                bottom_value: 100.0,
                top_value: 300.0,
                bottom_name: None,
                top_name: None,
                extra: Default::default(),
            }],
            ..Default::default()
        });
        for (id, top, width) in [("m01", false, 100.0), ("wide", true, 300.0)] {
            let mut l = master_layer(600.0, vec![Shape::Path(Path::rect(0.0, 0.0, width, 100.0))]);
            l.id = id.into();
            l.info = LayerInfoBox::new(LayerInfo {
                attrs: LayerAttrs { smart_poles: vec![SmartPole { property: "Width".into(), top }], ..Default::default() },
                ..Default::default()
            });
            part.layers.push(l);
        }
        f.glyphs.push(part);
        let mut c = Component::new("_part.bar", 50.0, 0.0);
        c.info =
            ComponentInfoBox::new(ComponentInfo { smart_values: vec![SmartValue { property: "Width".into(), value: 200.0 }], ..Default::default() });
        new_glyph(f, "user", master_layer(600.0, vec![Shape::Component(c)]));
        Ok(())
    })
    .unwrap();
    s
}

#[test]
fn a_smart_component_decomposes_to_its_outline_at_its_values() {
    for id in ["component.decompose", "glyph.decomposeGlyph"] {
        let mut s = smart_session();
        run(&mut s, id, json!({"glyph": "user"}));
        let l = layer(s.font().unwrap(), "user", "m01");
        assert_eq!(l.shapes.iter().map(bbox).collect::<Vec<_>>(), [(50.0, 0.0, 250.0, 100.0)], "{id}: the outline at Width 200, moved");
    }
}

/// `_corner.one` (an open path), `L` (a triangle with that corner on its node 0) and `Lcomp` (a
/// small square, then a component of `L`).
fn corner_session() -> Session {
    let mut s = Session::with_document();
    s.edit("fixture", |f| {
        let line = |pts: &[(f64, f64)]| pts.iter().map(|&(x, y)| Node::new(x, y, NodeKind::Line)).collect::<Vec<_>>();
        let corner = Path::new(false, line(&[(0.0, 50.0), (-50.0, 50.0), (-50.0, 0.0), (25.0, 0.0)]));
        new_glyph(f, "_corner.one", master_layer(0.0, vec![Shape::Path(corner)]));
        {
            let mut g = f.glyph_mut("L").unwrap();
            let l = &mut g.layers[0];
            l.shapes = vec![Shape::Path(Path::new(true, line(&[(100.0, 300.0), (200.0, 100.0), (414.0, 100.0)])))];
            l.info.hints = vec![CornerHint::new("_corner.one", 0, 0).to_hint()];
        }
        let comp = master_layer(600.0, vec![Shape::Path(Path::rect(0.0, -100.0, 10.0, -90.0)), Shape::Component(Component::new("L", 0.0, 0.0))]);
        new_glyph(f, "Lcomp", comp);
        Ok(())
    })
    .unwrap();
    s
}

#[test]
fn decompose_corner_fits_the_corner_into_its_path() {
    let mut s = corner_session();
    let before = s.doc().unwrap().font.clone();
    let fitted = corner::insert_corners(&before, layer(&before, "L", "m01")).unwrap().unwrap();
    assert_ne!(fitted, layer(&before, "L", "m01").shapes, "the fixture's corner changes the path");
    let r = run(&mut s, "cornerComponent.decompose", json!({"glyph": "L"}));
    assert_eq!(r["decomposed"], json!(1));
    let l = layer(s.font().unwrap(), "L", "m01");
    assert_eq!(l.shapes, fitted);
    assert!(l.info.hints.is_empty(), "the corner component is gone");
}

#[test]
fn decomposing_a_composite_fits_the_corners_of_its_base() {
    for id in ["glyph.decomposeGlyph", "component.decompose"] {
        let mut s = corner_session();
        let font = s.doc().unwrap().font.clone();
        let fitted = corner::insert_corners(&font, layer(&font, "L", "m01")).unwrap().unwrap();
        run(&mut s, id, json!({"glyph": "Lcomp"}));
        let l = layer(s.font().unwrap(), "Lcomp", "m01");
        assert_eq!(l.shapes[1..], fitted[..], "{id}");
    }
}

/// A second master `m02`; `A` on both; `B` on both: a square, a component of `A`, a square.
/// `B`'s first master has corner hints on both squares.
fn parts_session() -> Session {
    let mut s = Session::with_document();
    s.edit("fixture", |f| {
        let mut m = f.default_master()?.clone();
        m.id = "m02".into();
        m.name = "Bold".into();
        Arc::make_mut(&mut f.masters).push(m);
        {
            let mut a = f.glyph_mut("A")?;
            a.layers[0].shapes.push(Shape::Path(Path::rect(0.0, 0.0, 100.0, 100.0)));
            let mut l = Layer::new("m02", 650.0);
            l.shapes.push(Shape::Path(Path::rect(0.0, 0.0, 120.0, 100.0)));
            a.layers.push(l);
        }
        let mut b = f.glyph_mut("B")?;
        let l = &mut b.layers[0];
        l.shapes = vec![
            Shape::Path(Path::rect(0.0, 0.0, 50.0, 50.0)),
            Shape::Component(Component::new("A", 200.0, 0.0)),
            Shape::Path(Path::rect(400.0, 0.0, 450.0, 50.0)),
        ];
        l.info.hints = vec![CornerHint::new("_corner.x", 0, 0).to_hint(), CornerHint::new("_corner.x", 2, 0).to_hint()];
        let mut l = Layer::new("m02", 700.0);
        l.shapes = vec![
            Shape::Path(Path::rect(0.0, 0.0, 60.0, 60.0)),
            Shape::Component(Component::new("A", 210.0, 0.0)),
            Shape::Path(Path::rect(400.0, 0.0, 460.0, 60.0)),
        ];
        b.layers.push(l);
        Ok(())
    })
    .unwrap();
    s
}

#[test]
fn component_from_selection_moves_mixed_shapes_on_every_master() {
    let mut s = parts_session();
    let r = run(&mut s, "glyph.componentFromSelection", json!({"glyph": "B", "shapes": [0, 1]}));
    assert_eq!(r["name"], json!("_part.B"));
    assert_eq!(r["skipped"], json!([]));
    assert_eq!(r["selection"], json!({"glyph": "B", "layer": "m01", "shapes": [0]}));
    let f = s.font().unwrap();
    for (m, square) in [("m01", (0.0, 0.0, 50.0, 50.0)), ("m02", (0.0, 0.0, 60.0, 60.0))] {
        let b = layer(f, "B", m);
        assert_eq!(b.shapes.len(), 2, "{m}");
        assert!(matches!(&b.shapes[0], Shape::Component(c) if c.glyph == "_part.B" && c.transform.is_identity()), "{m}");
        let part = layer(f, "_part.B", m);
        assert_eq!(part.width, b.width, "{m}");
        assert_eq!(bbox(&part.shapes[0]), square, "{m}: the square keeps its coordinates");
        assert!(matches!(&part.shapes[1], Shape::Component(c) if c.glyph == "A"), "{m}");
    }
    assert_eq!(corner_shapes(layer(f, "B", "m01")), [1], "the kept square's hint follows it");
    assert_eq!(corner_shapes(layer(f, "_part.B", "m01")), [0], "the moved square's hint moves with it");
}

/// PostScript hints count paths, not shapes. Moving `B`'s first square and component into a part:
/// a stem on the kept square (path 1) stays on it as path 0, a stem on the moved square goes with
/// it, and a stem across both squares keeps its kept end and unlinks the moved one at its place.
#[test]
fn component_from_selection_keeps_stem_hints_on_their_paths() {
    use glyphcraft_hinting::{Edge, NodeRef, PsHint, ps_hints, set_ps_hints};
    let mut s = parts_session();
    let node = |path, n| Edge::Node(NodeRef::new(path, n));
    s.edit("stems", |f| {
        let mut g = f.glyph_mut("B")?;
        let l = g.layer_mut("m01").unwrap();
        let stems =
            [PsHint::stem(false, node(1, 0), node(1, 1)), PsHint::stem(false, node(0, 0), node(0, 1)), PsHint::stem(false, node(0, 1), node(1, 0))];
        set_ps_hints(l, &stems).unwrap();
        Ok(())
    })
    .unwrap();
    let r = run(&mut s, "glyph.componentFromSelection", json!({"glyph": "B", "shapes": [0, 1]}));
    assert_eq!(r["warnings"], json!([]), "{r}");
    assert_eq!(r["hintUpkeep"]["unlinked"], json!(1), "{r}");
    let f = s.font().unwrap();
    let ps = |l: &Layer| -> Vec<PsHint> { ps_hints(l).unwrap().into_iter().map(|(_, h)| h).collect() };
    let corners =
        |l: &Layer| -> Vec<CornerTarget> { l.info.hints.iter().filter_map(|h| corner::corner_hint(h).unwrap()).map(|c| c.target).collect() };

    let rest = layer(f, "B", "m01");
    let kept = ps(rest);
    assert_eq!(kept.len(), 2, "{kept:?}");
    assert_eq!((kept[0].origin, kept[0].other), (node(0, 0), Some(node(0, 1))), "the kept square is path 0 now");
    assert_eq!(kept[0].edges(rest).unwrap(), (400.0, 450.0));
    assert_eq!((kept[1].origin, kept[1].other), (Edge::Value(50.0), Some(node(0, 0))), "the end on the moved square is a number");
    assert_eq!(corners(rest), [CornerTarget::Node { shape: 1, node: 0 }]);

    let part = layer(f, "_part.B", "m01");
    let moved = ps(part);
    assert_eq!(moved.len(), 1, "{moved:?}");
    assert_eq!(moved[0].edges(part).unwrap(), (0.0, 50.0), "the moved square's stem goes with it");
    assert_eq!(corners(part), [CornerTarget::Node { shape: 0, node: 0 }]);
}

#[test]
fn a_part_with_an_underscore_name_does_not_export() {
    let mut s = parts_session();
    run(&mut s, "glyph.componentFromSelection", json!({"glyph": "B", "shapes": [0]}));
    assert!(!s.font().unwrap().glyph("_part.B").unwrap().export, "the suggested `_part.` name makes a part");
    run(&mut s, "glyph.componentFromSelection", json!({"glyph": "B", "shapes": [1], "name": "piece"}));
    assert!(s.font().unwrap().glyph("piece").unwrap().export, "any other name exports");
    run(&mut s, "glyph.newGlyph", json!({"name": "_connect"}));
    assert!(!s.font().unwrap().glyph("_connect").unwrap().export, "New Glyph follows the same rule");
}

#[test]
fn component_from_selection_refuses_a_taken_name() {
    let mut s = parts_session();
    let before = s.doc().unwrap().font.clone();
    let e = s.execute("glyph.componentFromSelection", &json!({"glyph": "B", "shapes": [0], "name": "A"})).unwrap_err().to_string();
    assert!(e.contains("already a glyph"), "{e}");
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before));
}

#[test]
fn a_master_without_matching_shapes_gets_an_empty_part_layer_and_undo_restores_the_font() {
    let mut s = parts_session();
    s.edit("setup", |f| {
        f.add_glyph("_part.B", Vec::new(), 0.0)?;
        let mut b = f.glyph_mut("B")?;
        b.layers[1].shapes[1] = Shape::Path(Path::rect(200.0, 0.0, 300.0, 60.0));
        Ok(())
    })
    .unwrap();
    let before = s.doc().unwrap().font.clone();
    let r = run(&mut s, "glyph.componentFromSelection", json!({"glyph": "B", "shapes": [0, 1]}));
    assert_eq!(r["name"], json!("_part.B.001"), "the suggested name skips the taken one");
    assert_eq!(r["skipped"][0]["layer"], json!("m02"));
    let f = s.font().unwrap();
    assert!(layer(f, "_part.B.001", "m02").shapes.is_empty());
    assert_eq!(layer(f, "B", "m02").shapes.len(), 3, "the master without matching shapes keeps them");
    assert_eq!(layer(f, "_part.B.001", "m01").shapes.len(), 2);
    run(&mut s, "edit.undo", json!({}));
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "one undo gives back the very font");
}

#[test]
fn decompose_for_all_masters_decomposes_every_master_layer() {
    let mut s = parts_session();
    let r = run(&mut s, "glyph.decomposeGlyphForAllMasters", json!({"glyphs": ["B", "C"]}));
    assert_eq!(r["glyphs"], json!(["B"]));
    let skipped: Vec<&str> = r["skipped"].as_array().unwrap().iter().map(|v| v["glyph"].as_str().unwrap()).collect();
    assert_eq!(skipped, ["C", "C"], "C has no components on m01 and no layer on m02");
    let f = s.font().unwrap();
    for (m, a) in [("m01", (200.0, 0.0, 300.0, 100.0)), ("m02", (210.0, 0.0, 330.0, 100.0))] {
        let b = layer(f, "B", m);
        assert!(b.shapes.iter().all(|sh| matches!(sh, Shape::Path(_))), "{m}");
        assert_eq!(bbox(&b.shapes[1]), a, "{m}: A's path of that master, moved");
    }
    assert_eq!(corner_shapes(layer(f, "B", "m01")), [0, 2], "one path per component: no hint moves");
}

/// A fan-out of components that draw nothing: `top` uses `mid` 1,000 times and `mid` uses the
/// empty `leaf` 1,000 times, a million visits for no shape. Each visit counts, so the command is
/// refused at once and the font is left as it was.
#[test]
fn nested_components_that_draw_nothing_still_count_and_are_refused_quickly() {
    let mut s = Session::with_document();
    s.edit("fan-out", |f| {
        new_glyph(f, "leaf", master_layer(0.0, vec![]));
        new_glyph(f, "mid", master_layer(0.0, (0..1_000).map(|_| Shape::Component(Component::new("leaf", 0.0, 0.0))).collect()));
        new_glyph(f, "top", master_layer(0.0, (0..1_000).map(|_| Shape::Component(Component::new("mid", 0.0, 0.0))).collect()));
        Ok(())
    })
    .unwrap();
    let before = s.doc().unwrap().font.clone();
    let started = std::time::Instant::now();
    let e = s.execute("glyph.decomposeGlyph", &json!({"glyph": "top"})).unwrap_err().to_string();
    assert!(started.elapsed() < std::time::Duration::from_secs(20), "took {:?}", started.elapsed());
    assert!(e.contains("visits more than"), "{e}");
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before));
}

/// Fitting a corner adds nodes to its path: a stem hint on nodes after it stays on them.
#[test]
fn decompose_corner_keeps_stem_hints_on_their_nodes() {
    use glyphcraft_hinting::{Edge, NodeRef, PsHint, ps_hints, set_ps_hints};
    let mut s = corner_session();
    let node = |n| Edge::Node(NodeRef::new(0, n));
    s.edit("stem", |f| {
        let mut g = f.glyph_mut("L")?;
        // The corner sits on node 1 of the triangle.
        set_ps_hints(g.layer_mut("m01").unwrap(), &[PsHint::stem(true, node(2), node(0))]).unwrap();
        Ok(())
    })
    .unwrap();
    run(&mut s, "cornerComponent.decompose", json!({"glyph": "L"}));
    let l = layer(s.font().unwrap(), "L", "m01");
    let ps: Vec<PsHint> = ps_hints(l).unwrap().into_iter().map(|(_, h)| h).collect();
    assert_eq!(ps.len(), 1, "{ps:?}");
    assert_ne!(ps[0].origin, node(2), "nodes were added before it");
    assert_eq!(ps[0].edges(l).unwrap(), (100.0, 300.0), "{ps:?}");
    assert!(matches!((ps[0].origin, ps[0].other), (Edge::Node(_), Some(Edge::Node(_)))), "{ps:?}");
}

/// Each anchor of a layer after propagation, read from its `*origin`, sorted by name.
fn anchor_places(s: &Session, glyph: &str, layer: &str) -> Vec<(String, f64, f64)> {
    let list = effective_anchors(s.font().unwrap(), glyph, layer).unwrap();
    // A layer of paths lists its anchors as stored, `*origin` among them.
    let (ox, oy) = list.iter().find(|a| a.name == "*origin").map_or((0.0, 0.0), |a| (a.x, a.y));
    let mut out: Vec<_> = list.into_iter().filter(|a| a.name != "*origin").map(|a| (a.name, a.x - ox, a.y - oy)).collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// [`composites`] with a second master and an intermediate layer between the two, each with another
/// `top` on `A`, and the automatic class of the capitals.
fn capitals() -> (Session, Vec<String>) {
    let mut s = composites();
    run(&mut s, "font.axes.add", json!({"name": "Weight", "tag": "wght", "value": 0}));
    run(&mut s, "font.master.add", json!({}));
    run(&mut s, "font.master.setAxisLocation", json!({"masters": [0], "location": [30]}));
    run(&mut s, "font.master.setAxisLocation", json!({"masters": [1], "location": [120]}));
    let ids: Vec<String> = s.font().unwrap().masters.iter().map(|m| m.id.clone()).collect();
    s.edit("layers", |f| {
        for name in ["A", "acutecomb", "Aacute"] {
            let mut g = f.glyph_mut(name)?;
            let base = g.layers.iter().find(|l| l.id == ids[0]).unwrap().clone();
            g.layers.retain(|l| l.id == ids[0]);
            for (id, master, moved) in [(ids[1].as_str(), &ids[1], 50.0), ("mid", &ids[0], 20.0)] {
                let mut l = base.clone();
                l.id = id.into();
                l.master.clone_from(master);
                for top in l.anchors.iter_mut().filter(|a| a.name == "top" && name == "A") {
                    top.x += moved;
                }
                g.layers.push(l);
            }
        }
        // Its corner glyph is not in this font.
        f.remove_glyph("Aacute.alt")?;
        // A new master's layers are empty; the box of `.notdef` has to be in both for the variable font.
        let mut notdef = f.glyph_mut(".notdef")?;
        let drawn = notdef.layers.iter().find(|l| l.id == ids[0]).unwrap().shapes.clone();
        notdef.layers.iter_mut().find(|l| l.id == ids[1]).unwrap().shapes = drawn;
        drop(notdef);
        // An `*origin` that moves the drawing of one master only.
        for (id, x) in [(&ids[0], 30.0), (&ids[1], 0.0)] {
            let mut g = f.glyph_mut("Aacute")?;
            let l = g.layers.iter_mut().find(|l| l.id == *id).unwrap();
            l.anchors.push(Anchor::new("*origin", x, x / 2.0));
        }
        let class = Snippet { name: "Uppercase".into(), code: "A Aacute".into(), automatic: true, ..Snippet::default() };
        Arc::make_mut(&mut f.features).classes.push(class);
        Ok(())
    })
    .unwrap();
    for name in ["A", "acutecomb", "Aacute"] {
        run(&mut s, "layers.setIntermediate", json!({"glyph": name, "layer": "mid", "coordinates": {"wght": 70}}));
    }
    let layers = vec![ids[0].clone(), ids[1].clone(), "mid".to_string()];
    (s, layers)
}

#[test]
fn removing_a_base_with_decompose_keeps_the_anchors_of_every_layer() {
    let (mut s, layers) = capitals();
    let before: Vec<_> = layers.iter().map(|id| anchor_places(&s, "Aacute", id)).collect();
    let font = s.font().unwrap().clone();
    // The same font with the glyph decomposed by hand.
    let (mut by_hand, _) = capitals();
    for id in &layers {
        run(&mut by_hand, "glyph.decomposeGlyph", json!({"glyph": "Aacute", "layer": id}));
    }
    run(&mut s, "glyph.removeGlyph", json!({"glyphs": ["A"], "components": "decompose", "featureCode": "remove"}));
    for (id, was) in layers.iter().zip(&before) {
        assert_eq!(&anchor_places(&s, "Aacute", id), was, "{id}");
        // The accent cannot stay a component: as the first part it would make `Aacute` a mark.
        assert_eq!(layer(s.font().unwrap(), "Aacute", id).shapes, layer(by_hand.font().unwrap(), "Aacute", id).shapes, "{id}");
    }
    let class = &s.font().unwrap().features.classes[0];
    assert!(!class.code.split_whitespace().any(|n| n == "A"), "{}", class.code);
    compile_variable(s.font().unwrap(), None, &Options::default(), &VariableOptions::default()).unwrap();
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(*s.font().unwrap(), font, "one Undo brings everything back");
}

#[test]
fn a_base_that_stays_after_the_accent_is_removed_stays_a_component() {
    let (mut s, layers) = capitals();
    let before: Vec<_> = layers.iter().map(|id| anchor_places(&s, "Aacute", id)).collect();
    run(&mut s, "glyph.removeGlyph", json!({"glyphs": ["acutecomb"], "components": "decompose"}));
    for (id, was) in layers.iter().zip(&before) {
        assert_eq!(&anchor_places(&s, "Aacute", id), was, "{id}");
        let shapes = &layer(s.font().unwrap(), "Aacute", id).shapes;
        assert!(matches!(shapes.first(), Some(Shape::Component(c)) if c.glyph == "A"), "{id}: {shapes:?}");
    }
}

#[test]
fn a_generated_class_that_goes_is_named_with_the_rules_that_use_it() {
    let (mut s, _) = capitals();
    s.edit("rule", |f| {
        let rule = Snippet { name: "ss01".into(), code: "sub a by @Uppercase;".into(), ..Snippet::default() };
        Arc::make_mut(&mut f.features).features.push(rule);
        Ok(())
    })
    .unwrap();
    let mut capitals: Vec<String> = ('A'..='Z').map(String::from).collect();
    capitals.push("Aacute".into());
    let asked = run(&mut s, "glyph.removeGlyph", json!({"glyphs": capitals, "confirm": false}));
    let named = asked["usedInCode"].as_array().unwrap();
    assert!(named.iter().any(|u| u["name"] == "@Uppercase" && u["place"].as_str().unwrap().contains("ss01")), "{asked}");
    let done = run(&mut s, "glyph.removeGlyph", json!({"glyphs": capitals, "components": "decompose", "featureCode": "keep"}));
    run(&mut s, "edit.undo", json!({}));
    let cut = run(&mut s, "glyph.removeGlyph", json!({"glyphs": capitals, "components": "decompose", "featureCode": "remove"}));
    assert!(!cut.to_string().contains("`@Uppercase`"), "{cut}");
    assert!(!s.font().unwrap().features.features.iter().any(|e| e.code.contains("@Uppercase")));
    let warnings = done["warnings"].as_array().unwrap();
    let of_class = warnings.iter().filter(|w| w.as_str().unwrap().starts_with("`@Uppercase`")).count();
    assert_eq!(of_class, 1, "{done}");
}

#[test]
fn the_masters_stay_compatible_when_only_one_needs_paths() {
    let (mut s, layers) = capitals();
    // Without `_top` the accent passes nothing new on as the first part of the second master.
    s.edit("accent", |f| {
        let mut g = f.glyph_mut("acutecomb")?;
        for l in g.layers.iter_mut().filter(|l| l.id == layers[1]) {
            l.anchors.retain(|a| a.name != "_top");
        }
        Ok(())
    })
    .unwrap();
    run(&mut s, "glyph.removeGlyph", json!({"glyphs": ["A"], "components": "decompose", "featureCode": "remove"}));
    for id in &layers {
        let shapes = &layer(s.font().unwrap(), "Aacute", id).shapes;
        assert!(shapes.iter().all(|sh| matches!(sh, Shape::Path(_))), "{id}: {shapes:?}");
    }
}

/// `ring`, a stroked closed path, and `ringed`, a component of it whose strokes are scaled with it: only turned in the first
/// master, turned and stretched in the second. Gives the ids of the masters.
fn stretched_stroke() -> (Session, Vec<String>) {
    let mut s = Session::with_document();
    run(&mut s, "font.axes.add", json!({"name": "Weight", "tag": "wght", "value": 0}));
    run(&mut s, "font.master.add", json!({}));
    run(&mut s, "font.master.setAxisLocation", json!({"masters": [0], "location": [30]}));
    run(&mut s, "font.master.setAxisLocation", json!({"masters": [1], "location": [120]}));
    let ids: Vec<String> = s.font().unwrap().masters.iter().map(|m| m.id.clone()).collect();
    s.edit("layers", |f| {
        let mut ring = Path::rect(0.0, 0.0, 200.0, 300.0);
        ring.info.attrs.stroke_width = Some(Dimension::Number(20.0));
        for (name, shape) in [("ring", Shape::Path(ring)), ("ringed", Shape::Component(Component::new("ring", 0.0, 0.0)))] {
            let mut g = Glyph::new(name);
            for id in &ids {
                let mut l = Layer::new(id.as_str(), 400.0);
                l.shapes.push(shape.clone());
                g.layers.push(l);
            }
            f.glyphs.push(g);
        }
        let mut notdef = f.glyph_mut(".notdef")?;
        let drawn = notdef.layers.iter().find(|l| l.id == ids[0]).unwrap().shapes.clone();
        notdef.layers.iter_mut().find(|l| l.id == ids[1]).unwrap().shapes = drawn;
        Ok(())
    })
    .unwrap();
    for (id, scale) in ids.iter().zip([100, 130]) {
        let to = json!({"glyph": "ringed", "layer": id, "scaleX": scale, "rotation": 30, "scaleStrokes": 100});
        run(&mut s, "component.setTransform", to);
    }
    (s, ids)
}

/// A stroke that becomes its outline on one master becomes it on all of them, with the same nodes.
#[test]
fn a_stroke_that_needs_its_outline_on_one_master_gets_it_on_all() {
    let kinds = |s: &Session, id: &str| -> Vec<Vec<NodeKind>> {
        let paths = layer(s.font().unwrap(), "ringed", id).shapes.iter().map(|shape| {
            let Shape::Path(p) = shape else { panic!("not a path: {shape:?}") };
            assert!(p.closed && p.info.attrs.stroke_width.is_none(), "{p:?}");
            p.nodes.iter().map(|n| n.kind).collect()
        });
        paths.collect()
    };
    let compiles = |s: &Session| compile_variable(s.font().unwrap(), None, &Options::default(), &VariableOptions::default()).unwrap();
    for (id, params) in [
        ("glyph.decomposeGlyphForAllMasters", json!({"glyph": "ringed"})),
        ("glyph.removeGlyph", json!({"glyphs": ["ring"], "components": "decompose"})),
    ] {
        let (mut s, ids) = stretched_stroke();
        compiles(&s);
        let r = run(&mut s, id, params);
        assert!(r["warnings"].as_array().is_none_or(Vec::is_empty), "{id}: {r}");
        assert!(!kinds(&s, &ids[0]).is_empty());
        assert_eq!(kinds(&s, &ids[0]), kinds(&s, &ids[1]), "{id}");
        compiles(&s);
    }

    // One master alone: the reply says that the other one doesn't match any more.
    for (id, warned) in [(0, false), (1, true)] {
        let (mut s, ids) = stretched_stroke();
        let r = run(&mut s, "component.decompose", json!({"glyph": "ringed", "layer": ids[id]}));
        assert_eq!(!r["warnings"].as_array().unwrap().is_empty(), warned, "{r}");
    }
}
