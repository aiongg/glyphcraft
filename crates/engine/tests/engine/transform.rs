//! Transformations (M3.5): the Palette's mirror, scale, rotate, slant and align commands,
//! Path › Align Selection, and Path › Transformations with its export string.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Alignment, Anchor, Component, Guide, LayerSide, Path, Shape, guide_data};
use glyphcraft_testkit::{oval, rect};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

/// The nodes of each path of a glyph's first master layer, as (x, y).
fn nodes(s: &mut Session, glyph: &str) -> Vec<Vec<(f64, f64)>> {
    let v = run(s, "layer.inspect", json!({"glyph": glyph}));
    v["shapes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|shape| {
            shape["nodes"].as_array().map(|n| n.iter().map(|n| (n["x"].as_f64().unwrap(), n["y"].as_f64().unwrap())).collect()).unwrap_or_default()
        })
        .collect()
}

/// The active font, for comparing before and after (undo steps and the journal left out).
fn font(s: &Session) -> Value {
    serde_json::to_value(s.font().unwrap()).unwrap()
}

fn anchor(s: &mut Session, glyph: &str, name: &str) -> (f64, f64) {
    let v = run(s, "layer.inspect", json!({"glyph": glyph}));
    let a = v["anchors"].as_array().unwrap().iter().find(|a| a["name"] == name).unwrap().clone();
    (a["x"].as_f64().unwrap(), a["y"].as_f64().unwrap())
}

/// `A` holds one closed path with a curve; every coordinate and the box centre (150, 100) are
/// whole numbers, so exact transformations give whole numbers back.
fn curvy() -> Session {
    let mut s = Session::with_document();
    let line = |x: f64, y: f64| json!({"x": x, "y": y});
    let off = |x: f64, y: f64| json!({"x": x, "y": y, "type": "offcurve"});
    let nodes = json!([line(0.0, 0.0), line(300.0, 0.0), off(300.0, 100.0), off(250.0, 200.0), {"x": 100, "y": 200, "type": "curve", "smooth": true}, line(0.0, 120.0)]);
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": nodes}));
    s
}

fn all_points(count: usize) -> Value {
    json!((0..count).map(|i| json!([0, i])).collect::<Vec<_>>())
}

#[test]
fn mirror_twice_and_four_quarter_turns_give_the_start_back() {
    let mut s = curvy();
    let start = nodes(&mut s, "A");
    let sel = json!({"glyph": "A", "points": all_points(6)});

    let v = run(&mut s, "transform.mirrorHorizontal", sel.clone());
    assert_eq!(v["origin"], json!([150.0, 100.0]), "the default origin is the center of the selection's box");
    assert_eq!(nodes(&mut s, "A")[0][0], (300.0, 0.0));
    run(&mut s, "transform.mirrorHorizontal", sel.clone());
    assert_eq!(nodes(&mut s, "A"), start);

    run(&mut s, "transform.mirrorVertical", sel.clone());
    assert_eq!(nodes(&mut s, "A")[0][0], (0.0, 200.0));
    run(&mut s, "transform.mirrorVertical", sel.clone());
    assert_eq!(nodes(&mut s, "A"), start);

    let mut quarter = sel.clone();
    quarter["angle"] = json!(90);
    run(&mut s, "transform.rotateCounterclockwise", quarter.clone());
    // (0, 0) turns a quarter counterclockwise about (150, 100).
    assert_eq!(nodes(&mut s, "A")[0][0], (250.0, -50.0));
    for _ in 0..3 {
        run(&mut s, "transform.rotateCounterclockwise", quarter.clone());
    }
    assert_eq!(nodes(&mut s, "A"), start);

    // About a fixed point; a box point would move, since the box of a turned shape is another box.
    let mut angle = sel.clone();
    angle["angle"] = json!(30);
    angle["origin"] = json!([150, 100]);
    run(&mut s, "transform.rotateClockwise", angle.clone());
    assert_ne!(nodes(&mut s, "A"), start);
    run(&mut s, "transform.rotateCounterclockwise", angle);
    let back = nodes(&mut s, "A");
    for (a, b) in back[0].iter().zip(&start[0]) {
        assert!((a.0 - b.0).abs() <= 1.0 && (a.1 - b.1).abs() <= 1.0, "{a:?} vs {b:?}: opposite buttons agree up to the grid");
    }
}

#[test]
fn a_whole_layer_of_several_glyphs_is_one_undo_step() {
    let mut s = Session::with_document();
    for g in ["A", "B"] {
        run(&mut s, "path.addPath", json!({"glyph": g, "nodes": rect(100.0, 0.0, 300.0, 700.0)}));
    }
    s.edit("anchor", |font| {
        let master = font.default_master()?.id.clone();
        font.glyph_mut("A")?.layer_mut(&master).unwrap().anchors.push(Anchor::new("top", 200.0, 700.0));
        Ok(())
    })
    .unwrap();
    let before = font(&s);

    // A metrics origin sits at half the advance width (600 / 2).
    let v = run(&mut s, "transform.mirrorHorizontal", json!({"glyphs": ["A", "B"], "origin": "baseline"}));
    assert_eq!((v["glyphs"].clone(), v["layers"].clone()), (json!(["A", "B"]), json!(2)));
    for g in ["A", "B"] {
        assert_eq!(nodes(&mut s, g)[0], [(500.0, 0.0), (300.0, 0.0), (300.0, 700.0), (500.0, 700.0)], "{g}");
    }
    assert_eq!(anchor(&mut s, "A", "top"), (400.0, 700.0), "a whole layer takes its anchors along");

    run(&mut s, "edit.undo", json!({}));
    assert_eq!(font(&s), before, "one undo step restores both glyphs");

    // Target lists name things in one glyph.
    assert!(s.execute("transform.scale", &json!({"glyphs": ["A"], "points": [[0, 0]], "x": 50})).is_err());
    assert!(s.execute("transform.scale", &json!({"glyph": "A", "glyphs": ["B"], "x": 50})).is_err());
    assert_eq!(font(&s), before);
}

/// What *All Masters* does in the Glyphs view: every master of every glyph, matching or not, as one step of Undo.
#[test]
fn all_masters_of_several_glyphs_change_in_one_undo_step() {
    let mut s = Session::with_document();
    for g in ["A", "B"] {
        run(&mut s, "path.addPath", json!({"glyph": g, "nodes": rect(100.0, 0.0, 300.0, 700.0)}));
    }
    let second = run(&mut s, "font.master.add", json!({"name": "Bold"}))["master"]["id"].as_str().unwrap().to_owned();
    // The drawings of the second master do not match those of the first.
    for g in ["A", "B"] {
        run(&mut s, "path.addPath", json!({"glyph": g, "layer": second, "nodes": rect(0.0, 0.0, 50.0, 50.0)}));
    }
    let before = font(&s);

    let v = run(&mut s, "transform.mirrorHorizontal", json!({"glyphs": ["A", "B"], "origin": "baseline", "matchLayers": true}));
    assert_eq!(v["layers"], json!(4));
    let drawn = |s: &Session, glyph: &str| {
        let glyph = s.font().unwrap().glyph(glyph).unwrap();
        glyph.layers.iter().map(|layer| serde_json::to_value(&layer.shapes).unwrap()).collect::<Vec<_>>()
    };
    let old: Value = before.clone();
    for name in ["A", "B"] {
        let was: glyphcraft_engine::model::Font = serde_json::from_value(old.clone()).unwrap();
        let was = was.glyph(name).unwrap();
        for (now, then) in drawn(&s, name).iter().zip(&was.layers) {
            assert_ne!(*now, serde_json::to_value(&then.shapes).unwrap(), "{name} {}", then.id);
        }
    }

    run(&mut s, "edit.undo", json!({}));
    assert_eq!(font(&s), before);
}

#[test]
fn scale_and_reverse_scale_undo_each_other() {
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(100.0, 0.0, 300.0, 700.0)}));
    let start = nodes(&mut s, "A");
    let p = json!({"glyph": "A", "x": 120, "origin": {"mode": "box", "boxPoint": "bottomLeft"}});
    run(&mut s, "transform.scale", p.clone());
    assert_eq!(nodes(&mut s, "A")[0][2], (340.0, 840.0), "without y both axes take x");
    run(&mut s, "transform.reverseScale", p);
    assert_eq!(nodes(&mut s, "A"), start, "reverse scale divides by 1.2, it does not multiply by 0.8");

    run(&mut s, "transform.scale", json!({"glyph": "A", "x": 50, "y": 200, "origin": [100, 0]}));
    assert_eq!(nodes(&mut s, "A")[0][2], (200.0, 1400.0));

    let before = font(&s);
    for bad in [
        json!({"glyph": "A", "x": 0}),
        json!({"glyph": "A", "x": 1e300}),
        json!({"glyph": "A"}),
        json!({"glyph": "A", "x": 50, "origin": {"mode": "reference"}}),
    ] {
        assert!(s.execute("transform.reverseScale", &bad).is_err(), "{bad}");
    }
    // A scale that throws points beyond the coordinate limit fails and changes nothing.
    assert!(s.execute("transform.scale", &json!({"glyph": "A", "x": 1_000_000})).is_err());
    assert_eq!(font(&s), before);
}

/// `transform.oppositeButtonsExact`: 7 × 0.9 = 6.3 rounds to 6 and 5 × 0.9 = 4.5 to 5; mapped
/// back, 5 / 0.9 rounds to 6, so only the remembered coordinates give the shape back.
#[test]
fn opposite_buttons_give_back_the_coordinates_exactly() {
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(0.0, 0.0, 5.0, 7.0)}));
    let start = nodes(&mut s, "A");
    let p = json!({"glyph": "A", "points": all_points(4), "x": 90, "origin": [0, 0]});
    run(&mut s, "transform.scale", p.clone());
    let scaled = nodes(&mut s, "A");
    assert_ne!(scaled, start);
    run(&mut s, "transform.reverseScale", p.clone());
    assert_eq!(nodes(&mut s, "A"), start, "reverse scale right after scale gives the start back");
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(nodes(&mut s, "A"), scaled, "the exact inverse is an undo step of its own");
    run(&mut s, "edit.redo", json!({}));

    // A rotation by an angle that is not a quarter turn, and back.
    let r = json!({"glyph": "A", "points": all_points(4), "angle": 30, "origin": [0, 0]});
    run(&mut s, "transform.rotateCounterclockwise", r.clone());
    run(&mut s, "transform.rotateClockwise", r);
    assert_eq!(nodes(&mut s, "A"), start);

    // An edit in between breaks the link: the reverse maps the rounded coordinates.
    run(&mut s, "transform.scale", p.clone());
    run(&mut s, "anchor.add", json!({"glyph": "A", "name": "top", "x": 3, "y": 9}));
    run(&mut s, "transform.reverseScale", p.clone());
    assert_ne!(nodes(&mut s, "A"), start, "the rounded coordinates drift");

    // Other targets or another origin break it too.
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(0.0, 0.0, 5.0, 7.0)}));
    run(&mut s, "transform.scale", p.clone());
    let mut other = p.clone();
    other["origin"] = json!([0, 1]);
    run(&mut s, "transform.reverseScale", other);
    assert_ne!(nodes(&mut s, "A"), start);
}

/// `transform.originCjkLayerCenter`: a metrics origin of a han glyph is the layer's centre.
#[test]
fn a_cjk_glyph_takes_the_layer_centre_for_a_metrics_origin() {
    let mut s = Session::with_document();
    run(&mut s, "glyph.newGlyph", json!({"name": "uni4E00", "unicodes": [0x4E00]}));
    run(&mut s, "path.addPath", json!({"glyph": "uni4E00", "nodes": rect(100.0, 0.0, 300.0, 700.0)}));
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(100.0, 0.0, 300.0, 700.0)}));

    let centre = run(&mut s, "transform.mirrorVertical", json!({"glyph": "uni4E00", "origin": {"mode": "layer"}}))["origin"].clone();
    run(&mut s, "edit.undo", json!({}));
    let metric = run(&mut s, "transform.mirrorVertical", json!({"glyph": "uni4E00", "origin": "xHeight"}))["origin"].clone();
    assert_eq!(metric, centre, "the metric height gives way to the layer centre");
    assert_ne!(centre[1], json!(0.0));

    let latin = run(&mut s, "transform.mirrorVertical", json!({"glyph": "A", "origin": "baseline"}))["origin"].clone();
    assert_eq!(latin[1], json!(0.0), "a Latin glyph keeps the metric height");
}

#[test]
fn slants_shear_by_the_tangent_about_the_origin() {
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(100.0, 0.0, 300.0, 700.0)}));
    let start = nodes(&mut s, "A");
    run(&mut s, "transform.slantRight", json!({"glyph": "A", "angle": 45, "origin": "baseline"}));
    assert_eq!(nodes(&mut s, "A")[0], [(100.0, 0.0), (300.0, 0.0), (1000.0, 700.0), (800.0, 700.0)]);
    run(&mut s, "transform.slantLeft", json!({"glyph": "A", "angle": 45, "origin": "baseline"}));
    assert_eq!(nodes(&mut s, "A"), start);

    run(&mut s, "transform.slantUp", json!({"glyph": "A", "angle": 45, "origin": [0, 0]}));
    assert_eq!(nodes(&mut s, "A")[0][1], (300.0, 300.0), "right of the origin moves up");
    run(&mut s, "transform.slantDown", json!({"glyph": "A", "angle": 45, "origin": [0, 0]}));
    assert_eq!(nodes(&mut s, "A"), start);

    assert!(s.execute("transform.slantRight", &json!({"glyph": "A", "angle": 90})).is_err());
}

#[test]
fn handles_anchors_guides_and_components_move_with_the_selection() {
    let mut s = curvy();
    s.edit("setup", |font| {
        let master = font.default_master()?.id.clone();
        if let Some(m) = Arc::make_mut(&mut font.masters).first_mut() {
            m.guides.push(Guide { x: 0.0, y: 500.0, ..Guide::default() });
        }
        let mut g = font.glyph_mut("A")?;
        let l = g.layer_mut(&master).unwrap();
        l.shapes.push(Shape::Component(Component::new("B", 10.0, 0.0)));
        l.anchors.push(Anchor::new("top", 50.0, 700.0));
        l.info.guides.push(Guide { x: 20.0, angle: 90.0, ..Guide::default() });
        l.parts_mut(LayerSide::Background).shapes.push(Shape::Path(Path::rect(0.0, 0.0, 10.0, 10.0)));
        Ok(())
    })
    .unwrap();

    // The curve node (index 4) carries its handle (3); the other handle (2) belongs to node 1.
    run(&mut s, "transform.mirrorHorizontal", json!({"glyph": "A", "points": [[0, 4]], "origin": [100, 0]}));
    let n = nodes(&mut s, "A");
    assert_eq!((n[0][4], n[0][3], n[0][2]), ((100.0, 200.0), (-50.0, 200.0), (300.0, 100.0)));

    // A component keeps a decomposed placement under a mirror.
    run(&mut s, "transform.mirrorHorizontal", json!({"glyph": "A", "shapes": [1], "origin": [0, 0]}));
    let v = run(&mut s, "layer.inspect", json!({"glyph": "A"}));
    assert_eq!(v["shapes"][1]["transform"], json!([-1.0, 0.0, 0.0, 1.0, -10.0, 0.0]));

    // A quarter turn about the origin: a vertical guide at x = 20 becomes a horizontal one.
    run(
        &mut s,
        "transform.rotateCounterclockwise",
        json!({"glyph": "A", "anchors": ["top"], "guides": [{"scope": "local", "index": 0}, {"scope": "global", "index": 0}], "angle": 90, "origin": [0, 0]}),
    );
    let v = run(&mut s, "layer.inspect", json!({"glyph": "A"}));
    assert_eq!((v["anchors"][0]["x"].clone(), v["anchors"][0]["y"].clone()), (json!(-700.0), json!(50.0)));
    assert_eq!((v["guides"][0]["x"].clone(), v["guides"][0]["y"].clone(), v["guides"][0]["angle"].clone()), (json!(0.0), json!(20.0), json!(180.0)));
    assert_eq!((v["guides"][1]["x"].clone(), v["guides"][1]["y"].clone(), v["guides"][1]["angle"].clone()), (json!(-500.0), json!(0.0), json!(90.0)));

    // The background is addressed with `side`.
    run(&mut s, "transform.scale", json!({"glyph": "A", "side": "background", "x": 200, "origin": [0, 0]}));
    let v = run(&mut s, "layer.inspect", json!({"glyph": "A", "side": "background"}));
    assert_eq!(v["shapes"][0]["nodes"][2]["x"], json!(20.0));

    // A locked glyph refuses, and nothing changes.
    s.edit("lock", |font| {
        font.glyph_mut("A")?.info.locked = true;
        Ok(())
    })
    .unwrap();
    let before = font(&s);
    let e = s.execute("transform.mirrorVertical", &json!({"glyph": "A"})).unwrap_err().to_string();
    assert!(e.contains("locked"), "{e}");
    assert_eq!(font(&s), before);
}

/// With all of a letter chosen its anchors go along; with a part of it chosen they stay, and a locked one always does.
#[test]
fn anchors_go_along_with_a_whole_letter() {
    let start = || {
        let mut s = Session::with_document();
        run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(0.0, 0.0, 100.0, 100.0)}));
        run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(200.0, 0.0, 300.0, 100.0)}));
        s.edit("anchors", |font| {
            let mut fixed = Anchor::new("bottom", 50.0, 700.0);
            fixed.info.locked = true;
            font.glyph_mut("A")?.layers[0].anchors = vec![Anchor::new("top", 50.0, 700.0), fixed];
            Ok(())
        })
        .unwrap();
        s
    };
    let every: Vec<[usize; 2]> = [0, 1].iter().flat_map(|s| (0..4).map(move |n| [*s, n])).collect();
    let slant = |key: &str, list: Value| json!({"glyph": "A", key: list, "slant": 45, "origin": "baseline"});
    for (params, x) in [
        (slant("points", json!(every)), 750.0),
        (slant("shapes", json!([0, 1])), 750.0),
        (slant("shapes", json!([0])), 50.0),
        (slant("anchors", json!(["top"])), 750.0),
    ] {
        let mut s = start();
        run(&mut s, "path.transformations", params.clone());
        assert_eq!((anchor(&mut s, "A", "top"), anchor(&mut s, "A", "bottom")), ((x, 700.0), (50.0, 700.0)), "{params}");
    }
    // The box is that of what was chosen: its left bottom corner stays where it is.
    let mut s = start();
    run(&mut s, "transform.scale", json!({"glyph": "A", "shapes": [0, 1], "x": 50, "origin": {"mode": "box", "boxPoint": "bottomLeft"}}));
    assert_eq!((nodes(&mut s, "A")[1][1], anchor(&mut s, "A", "top")), ((150.0, 0.0), (25.0, 350.0)));
}

/// `A`: shape 0 is rect(0, 0, 100, 100), shape 1 rect(200, 50, 250, 300); the background holds
/// rect(10, 10, 90, 90).
fn two_rects() -> Session {
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(0.0, 0.0, 100.0, 100.0)}));
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(200.0, 50.0, 250.0, 300.0)}));
    run(&mut s, "path.addPath", json!({"glyph": "A", "side": "background", "nodes": rect(10.0, 10.0, 90.0, 90.0)}));
    s
}

#[test]
fn align_buttons_line_objects_up_on_the_selection_box() {
    let mut s = two_rects();
    let shapes = json!({"glyph": "A", "shapes": [0, 1]});
    let before = font(&s);
    run(&mut s, "transform.alignLeft", shapes.clone());
    assert_eq!(nodes(&mut s, "A")[1][0], (0.0, 50.0));
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "transform.alignTop", shapes.clone());
    assert_eq!(nodes(&mut s, "A")[0][0], (0.0, 200.0));
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "transform.alignCenterHorizontal", shapes.clone());
    let n = nodes(&mut s, "A");
    assert_eq!((n[0][0].0, n[0][1].0, n[1][0].0, n[1][1].0), (75.0, 175.0, 100.0, 150.0), "both centred on x = 125");
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(font(&s), before);

    // Two nodes of different paths: each node is one object; (250, 300) goes to x = 0.
    run(&mut s, "transform.alignLeft", json!({"glyph": "A", "points": [[0, 0], [1, 2]]}));
    let n = nodes(&mut s, "A");
    assert_eq!((n[0][0], n[1][2], n[1][1]), ((0.0, 0.0), (0.0, 300.0), (250.0, 50.0)));
    run(&mut s, "edit.undo", json!({}));

    // One object: nothing to align with; the result says so and nothing changes.
    let v = run(&mut s, "transform.alignBottom", json!({"glyph": "A", "shapes": [1]}));
    assert_eq!(v["moved"], json!(0));
    assert!(v["message"].is_string());
    assert_eq!(font(&s), before);
}

/// `transform.supportedObjects`: a guide aligns by the point it passes through and keeps its
/// angle; an annotation aligns by its position; a global guide moves on the master.
#[test]
fn a_transformed_guides_band_and_markers_go_with_it() {
    let mut s = curvy();
    s.edit("setup", |font| {
        let master = font.default_master()?.id.clone();
        let mut guide = Guide { x: 20.0, y: 100.0, ..Guide::default() };
        guide_data::set_thickness(&mut guide, Some(30.0)).unwrap();
        guide_data::set_markers(&mut guide, &[40.0]).unwrap();
        font.glyph_mut("A")?.layer_mut(&master).unwrap().info.guides.push(guide);
        Ok(())
    })
    .unwrap();
    let of = |s: &Session| {
        let g = s.font().unwrap().glyph("A").unwrap().layers[0].info.guides[0].clone();
        (g.y, guide_data::thickness(&g), guide_data::markers(&g))
    };
    let guides = json!([{"scope": "local", "index": 0}]);
    run(&mut s, "transform.scale", json!({"glyph": "A", "guides": guides, "x": 200, "y": 300, "origin": [0, 0]}));
    assert_eq!(of(&s), (300.0, Some(90.0), vec![80.0]));
    // The band above the guide lies below it once mirrored.
    run(&mut s, "transform.mirrorVertical", json!({"glyph": "A", "guides": guides, "origin": [0, 0]}));
    assert_eq!(of(&s), (-300.0, Some(-90.0), vec![80.0]));
    run(&mut s, "transform.rotateCounterclockwise", json!({"glyph": "A", "guides": guides, "angle": 90, "origin": [0, 0]}));
    assert_eq!((of(&s).1, of(&s).2), (Some(-90.0), vec![80.0]));
}

#[test]
fn align_buttons_move_guides_and_annotations() {
    let mut s = two_rects();
    s.edit("guides", |font| {
        let master = font.default_master()?.id.clone();
        if let Some(m) = Arc::make_mut(&mut font.masters).first_mut() {
            m.guides.push(Guide { x: 600.0, y: 500.0, ..Guide::default() });
        }
        let mut g = font.glyph_mut("A")?;
        g.layer_mut(&master).unwrap().info.guides.push(Guide { x: 400.0, y: 10.0, angle: 90.0, ..Guide::default() });
        Ok(())
    })
    .unwrap();
    run(&mut s, "annotation.add", json!({"glyph": "A", "type": "text", "position": [500.5, 20]}));
    let p = json!({
        "glyph": "A",
        "shapes": [0, 1],
        "guides": [{"scope": "local", "index": 0}, {"scope": "global", "index": 0}],
        "annotations": [0],
    });
    let v = run(&mut s, "transform.alignLeft", p);
    assert_eq!(v["moved"], json!(4), "shape 1, both guides and the note move; shape 0 is already at x = 0");
    let font = s.font().unwrap();
    let layer = font.glyph("A").unwrap().layer("m01").unwrap();
    let guide = &layer.info.guides[0];
    assert_eq!((guide.x, guide.y, guide.angle), (0.0, 10.0, 90.0));
    assert_eq!((layer.info.annotations[0].x, layer.info.annotations[0].y), (0.0, 20.0));
    assert_eq!(font.masters[0].guides[0].x, 0.0);
}

#[test]
fn align_selection_puts_points_on_one_coordinate() {
    let mut s = two_rects();
    let before = font(&s);
    // The box of (0, 0), (100, 0) and (200, 50) is wider than tall: they share one y, the
    // box centre's by default.
    let pts = json!({"glyph": "A", "points": [[0, 0], [0, 1], [1, 0]]});
    let v = run(&mut s, "path.alignSelection", pts.clone());
    assert_eq!((v["axis"].clone(), v["coordinate"].clone(), v["moved"].clone()), (json!("y"), json!(25.0), json!(3)));
    let n = nodes(&mut s, "A");
    assert_eq!((n[0][0], n[0][1], n[1][0]), ((0.0, 25.0), (100.0, 25.0), (200.0, 25.0)));
    run(&mut s, "edit.undo", json!({}));

    let mut low = pts.clone();
    low["origin"] = json!({"mode": "box", "boxPoint": "bottomLeft"});
    run(&mut s, "path.alignSelection", low);
    assert_eq!(nodes(&mut s, "A")[1][0], (200.0, 0.0));
    run(&mut s, "edit.undo", json!({}));

    let mut vertical = pts;
    vertical["axis"] = json!("vertical");
    let v = run(&mut s, "path.alignSelection", vertical);
    assert_eq!((v["axis"].clone(), v["coordinate"].clone()), (json!("x"), json!(100.0)));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(font(&s), before);

    // One node goes onto the nearest node of the background.
    let v = run(&mut s, "path.alignSelection", json!({"glyph": "A", "points": [[0, 2]]}));
    assert_eq!(v["to"], json!([90.0, 90.0]));
    assert_eq!(nodes(&mut s, "A")[0][2], (90.0, 90.0));
}

#[test]
fn the_string_form_and_the_parameter_form_write_and_run_alike() {
    let setup = || {
        let mut s = Session::with_document();
        for g in ["A", "B"] {
            run(&mut s, "path.addPath", json!({"glyph": g, "nodes": rect(100.0, 0.0, 300.0, 700.0)}));
        }
        s
    };
    let settings = json!({"scale": {"x": 90}, "slant": 10, "translate": {"x": 20, "y": 0}, "origin": "xHeight"});
    let copied = run(&mut setup(), "path.transformations.copyFilterParameter", settings);
    let text = copied["text"].as_str().unwrap().to_string();
    assert_eq!(text, "Transformations;ScaleX:90;ScaleY:90;Slant:10;SlantCorrection:0;OffsetX:20;Origin:2;");

    // The string acts as the reference compiler's filter does: about x = 0 and the metric height,
    // the points left unrounded, the advance scaled with the outline.
    let mut a = setup();
    let width = a.font().unwrap().glyph("A").unwrap().layers[0].width;
    run(&mut a, "path.transformations", json!({"glyphs": ["A"], "string": "Transformations;ScaleX:90;ScaleY:90;OffsetX:20;Origin:4;"}));
    let mut by_params = setup();
    run(&mut by_params, "path.transformations", json!({"glyphs": ["A"], "scale": {"x": 90}, "translate": {"x": 20, "y": 0}, "origin": [0, 0]}));
    for (p, q) in nodes(&mut a, "A")[0].iter().zip(&nodes(&mut by_params, "A")[0]) {
        assert!((p.0 - q.0).abs() < 1e-6 && (p.1 - q.1).abs() < 1e-6, "{p:?} {q:?}");
    }
    assert!((a.font().unwrap().glyph("A").unwrap().layers[0].width - width * 0.9).abs() < 1e-6);
    assert_eq!(by_params.font().unwrap().glyph("A").unwrap().layers[0].width, width, "the palette form keeps the advance");
    // Slant comes before scale in the string: a point at (100, 700) with ScaleX:200;Slant:45.
    let mut s = setup();
    run(&mut s, "path.transformations", json!({"glyphs": ["A"], "string": "Transformations;ScaleX:200;Slant:45;Origin:4;"}));
    let left = nodes(&mut s, "A")[0].iter().filter(|p| p.1 == 700.0).map(|p| p.0).fold(f64::INFINITY, f64::min);
    assert!((left - 2.0 * (100.0 + 700.0)).abs() < 1e-6, "{left}");

    // The example the reference's dialog copies.
    let v = run(&mut a, "path.transformations.copyFilterParameter", json!({"slant": 10, "origin": "baseline"}));
    assert_eq!(v["text"], json!("Transformations;Slant:10;SlantCorrection:0;Origin:4;"));
    let v = run(&mut a, "path.transformations.copyPreFilterParameter", json!({"slant": 10}));
    assert_eq!((v["text"].clone(), v["parameter"].clone()), (json!("Transformations;Slant:10;SlantCorrection:0;Origin:4;"), json!("PreFilter")));
}

/// `text` run as an export string on `glyph` puts its nodes and its advance where `settings` puts them.
fn string_matches_settings(base: &Session, glyph: &str, text: &str, settings: &Value) {
    let copy = || {
        let mut s = Session::with_document();
        let from = base.font().unwrap().clone();
        s.edit("the same font", |font| {
            *font = from.clone();
            Ok(())
        })
        .unwrap();
        s
    };
    let width = |s: &Session| s.font().unwrap().glyph(glyph).unwrap().layers[0].width;
    let mut by_string = copy();
    run(&mut by_string, "path.transformations", json!({"glyphs": [glyph], "string": text}));
    let mut by_settings = copy();
    let mut params = settings.clone();
    params["glyphs"] = json!([glyph]);
    run(&mut by_settings, "path.transformations", params);
    let (a, b) = (nodes(&mut by_string, glyph), nodes(&mut by_settings, glyph));
    assert_eq!(a[0].len(), b[0].len());
    // The settings round to the grid, the string does not.
    for (p, q) in a[0].iter().zip(&b[0]) {
        assert!((p.0 - q.0).abs() <= 0.501 && (p.1 - q.1).abs() <= 0.501, "{glyph} {text}: {p:?} {q:?}");
    }
    assert_eq!(width(&by_string), width(&by_settings), "{glyph} {text}");
}

fn set_widths(s: &mut Session, value: f64) {
    s.edit("widths", |font| {
        for i in 0..font.glyphs.len() {
            for l in &mut font.glyphs.get_mut_at(i).unwrap().layers {
                l.width = value;
            }
        }
        Ok(())
    })
    .unwrap();
}

/// The export scales about x = 0, the dialog about half the advance: in a font of one advance
/// the copied string makes up for it, in any other the reply warns.
#[test]
fn a_copied_filter_string_gives_the_dialogs_result_when_all_advances_are_equal() {
    let copy = |s: &mut Session, settings: &Value| run(s, "path.transformations.copyFilterParameter", settings.clone());
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(100.0, 0.0, 300.0, 700.0)}));
    run(&mut s, "path.addPath", json!({"glyph": "B", "nodes": rect(40.0, -20.0, 550.0, 500.0)}));
    let settings = json!({"scale": {"x": 80}, "slant": 10, "translate": {"x": 20, "y": -5}, "origin": "xHeight"});

    // The advances differ: the settings as they are, and a warning.
    let plain = "Transformations;ScaleX:80;ScaleY:80;Slant:10;SlantCorrection:0;OffsetX:20;OffsetY:-5;Origin:2;";
    let v = copy(&mut s, &settings);
    assert_eq!(v["text"], json!(plain));
    assert!(v["warnings"][0].as_str().unwrap().contains("different advances"), "{v}");
    let none = run(&mut Session::new(), "path.transformations.copyFilterParameter", settings.clone());
    assert_eq!((none["text"].clone(), none["warnings"].as_array().unwrap().len()), (json!(plain), 1), "no font is open");

    // One advance: 20 + 600 / 2 × (1 - 0.8) = 80.
    set_widths(&mut s, 600.0);
    let v = copy(&mut s, &settings);
    assert_eq!(v["warnings"], json!([]));
    assert_eq!(v["text"], json!("Transformations;Width:600;ScaleX:80;ScaleY:80;Slant:10;SlantCorrection:0;OffsetX:80;OffsetY:-5;Origin:2;"));
    for glyph in ["A", "B"] {
        string_matches_settings(&s, glyph, v["text"].as_str().unwrap(), &settings);
    }

    // A glyph that is not exported does not count; an exported one without an outline does.
    let space = |s: &mut Session, export: bool| {
        s.edit("space", |font| {
            let i = font.glyphs.iter().position(|g| g.name == "space").unwrap();
            let mut g = font.glyphs.get_mut_at(i).unwrap();
            g.export = export;
            g.layers[0].width = 250.0;
            Ok(())
        })
        .unwrap();
    };
    space(&mut s, false);
    assert_eq!(copy(&mut s, &settings), v);
    space(&mut s, true);
    assert_eq!(copy(&mut s, &settings)["text"], json!(plain));

    // Without a horizontal scale the two agree in any font.
    let v = copy(&mut s, &json!({"scale": {"x": 100, "y": 90}}));
    assert_eq!((v["text"].clone(), v["warnings"].clone()), (json!("Transformations;ScaleY:90;Origin:4;"), json!([])));
    // Two scales and a slant: the order of the two matters, and no offset makes up for it.
    set_widths(&mut s, 600.0);
    let v = copy(&mut s, &json!({"scale": {"x": 100, "y": 90}, "slant": 10}));
    assert_eq!(v["text"], json!("Transformations;ScaleY:90;Slant:10;SlantCorrection:0;Origin:4;"));
    assert!(v["warnings"][0].as_str().unwrap().contains("slants before it scales"), "{v}");
}

/// The dialog turns a han glyph about its layer centre, the export about the metric height.
#[test]
fn a_copied_filter_string_makes_up_for_the_origin_of_han_glyphs() {
    let mut s = Session::with_document();
    run(&mut s, "glyph.newGlyph", json!({"name": "uni4E00", "unicodes": [0x4E00]}));
    run(&mut s, "path.addPath", json!({"glyph": "uni4E00", "nodes": rect(100.0, 0.0, 300.0, 700.0)}));
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(100.0, 0.0, 300.0, 700.0)}));
    let slant = json!({"slant": 10});
    let v = run(&mut s, "path.transformations.copyPreFilterParameter", slant.clone());
    assert_eq!(v["text"], json!("Transformations;Slant:10;SlantCorrection:0;Origin:4;"), "a Latin and a han glyph need different offsets");
    assert!(v["warnings"][0].as_str().unwrap().contains("ideographic"), "{v}");

    s.edit("han only", |font| {
        for i in 0..font.glyphs.len() {
            let mut g = font.glyphs.get_mut_at(i).unwrap();
            g.export = g.name == "uni4E00";
        }
        Ok(())
    })
    .unwrap();
    for settings in [slant, json!({"scale": {"x": 80}, "slant": 10, "origin": "xHeight"})] {
        let v = run(&mut s, "path.transformations.copyPreFilterParameter", settings.clone());
        assert_eq!(v["warnings"], json!([]), "{v}");
        assert!(v["text"].as_str().unwrap().contains("OffsetX:"), "{v}");
        string_matches_settings(&s, "uni4E00", v["text"].as_str().unwrap(), &settings);
    }
}

#[test]
fn the_export_string_changes_metrics_after_the_transformation() {
    let width = |s: &Session, g: &str| s.font().unwrap().glyph(g).unwrap().layers[0].width;
    let setup = || {
        let mut s = Session::with_document();
        for g in ["A", "B"] {
            run(&mut s, "path.addPath", json!({"glyph": g, "nodes": rect(100.0, 0.0, 300.0, 700.0)}));
            run(&mut s, "glyph.transformMetrics", json!({"glyph": g, "width": 500}));
        }
        s
    };
    let mut s = setup();
    run(&mut s, "path.transformations", json!({"glyphs": ["A"], "string": "Transformations;LSB:+120;RSB:35;ScaleX:50;Origin:4;"}));
    let n = nodes(&mut s, "A");
    assert_eq!(n[0][1].0 - n[0][0].0, 100.0, "half as wide");
    assert_eq!(width(&s, "A") - n[0][1].0, 35.0, "the right sidebearing is set");
    let mut plain = setup();
    run(&mut plain, "path.transformations", json!({"glyphs": ["A"], "scale": {"x": 50, "y": 100}, "origin": [0, 0]}));
    assert_eq!(n[0][0].0 - nodes(&mut plain, "A")[0][0].0, 120.0, "the left one grows");
    // One undo step brings everything back.
    run(&mut s, "edit.undo", json!({}));
    assert_eq!((nodes(&mut s, "A"), width(&s, "A")), (nodes(&mut setup(), "A"), 500.0));

    let mut s = setup();
    run(&mut s, "path.transformations", json!({"string": "Transformations;Width:-40;Origin:4;include:B"}));
    assert_eq!((width(&s, "A"), width(&s, "B")), (500.0, 460.0));
    run(&mut s, "path.transformations", json!({"string": "Transformations;Width:610;Origin:4;include:B"}));
    assert_eq!(width(&s, "B"), 610.0);
}

#[test]
fn cursivy_keeps_round_strokes_and_straight_stems() {
    let mut s = Session::with_document();
    run(&mut s, "font.stems.add", json!({"orientation": "vertical", "values": {"m01": 80}}));
    run(&mut s, "font.stems.add", json!({"orientation": "horizontal", "values": {"m01": 80}}));
    // An o: a counter-clockwise oval with a clockwise one in it.
    let mut inner = oval(300.0, 250.0, 170.0, 170.0);
    inner.as_array_mut().unwrap()[1..].reverse();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": oval(300.0, 250.0, 250.0, 250.0)}));
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": inner}));
    run(&mut s, "path.addPath", json!({"glyph": "B", "nodes": rect(100.0, 0.0, 180.0, 700.0)}));
    let start = font(&s);
    run(&mut s, "path.transformations", json!({"glyphs": ["A", "B"], "slant": 12}));
    let plain = (nodes(&mut s, "A"), nodes(&mut s, "B"));
    run(&mut s, "edit.undo", json!({}));
    // The export string with SlantCorrection runs the same.
    run(&mut s, "path.transformations", json!({"glyphs": ["A", "B"], "string": "Transformations;Slant:12;SlantCorrection:1;Origin:4;"}));
    // The string leaves its points unrounded; the palette form rounds to the grid.
    let rounded = |v: Vec<Vec<(f64, f64)>>| -> Vec<Vec<(f64, f64)>> {
        v.into_iter().map(|p| p.into_iter().map(|(x, y)| (x.round(), y.round())).collect()).collect()
    };
    let by_string = (rounded(nodes(&mut s, "A")), rounded(nodes(&mut s, "B")));
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "path.transformations", json!({"glyphs": ["A", "B"], "slant": 12, "cursivy": true}));
    let cursivy = (nodes(&mut s, "A"), nodes(&mut s, "B"));
    assert_eq!(cursivy, by_string);
    assert_eq!(cursivy.1, plain.1, "a straight stem is slanted only");

    // The middle of the first quarter, where the strokes run diagonally, of both ovals.
    let mid = |p: &[(f64, f64)], quarter: usize| {
        let at = |k: usize| p[(quarter * 3 + k) % 12];
        let b = |f: fn((f64, f64)) -> f64| (f(at(0)) + 3.0 * f(at(1)) + 3.0 * f(at(2)) + f(at(3))) / 8.0;
        (b(|q| q.0), b(|q| q.1))
    };
    // The inner oval runs the other way, so its last quarter lies by the outer one's first.
    let across = |g: &[Vec<(f64, f64)>]| {
        let (a, b) = (mid(&g[0], 0), mid(&g[1], 3));
        (a.0 - b.0).hypot(a.1 - b.1)
    };
    let (thick, kept) = (across(&plain.0) / 80.0, across(&cursivy.0) / 80.0);
    assert!(thick > 1.09, "a plain slant thickens the top right: {thick}");
    assert!((kept - 1.0).abs() < 0.03 + 0.5 / 80.0, "{kept}");
    // The tops and bottoms keep their places.
    for k in [3, 9] {
        assert_eq!(cursivy.0[0][k], plain.0[0][k]);
    }
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(font(&s), start);
}

#[test]
fn transformations_follow_their_targets() {
    let mut s = Session::with_document();
    for g in ["A", "B"] {
        run(&mut s, "path.addPath", json!({"glyph": g, "nodes": rect(100.0, 0.0, 300.0, 700.0)}));
    }
    // A string without glyph or glyphs runs on every glyph its scoping lets through.
    let v = run(&mut s, "path.transformations", json!({"string": "Transformations;OffsetX:10;Origin:4;include:B"}));
    assert_eq!(v["glyphs"], json!(["B"]));
    assert_eq!(nodes(&mut s, "B")[0][0], (110.0, 0.0));
    assert_eq!(nodes(&mut s, "A")[0][0], (100.0, 0.0));

    // Selected points only.
    run(&mut s, "path.transformations", json!({"glyph": "A", "points": [[0, 2]], "translate": {"x": 5, "y": 5}}));
    let n = nodes(&mut s, "A");
    assert_eq!((n[0][2], n[0][3]), ((305.0, 705.0), (100.0, 700.0)));
}

/// `A` a rectangle from (100, 0) to (300, 700), `B` that glyph as a component at (30, 40), placed by hand.
fn composite() -> Session {
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(100.0, 0.0, 300.0, 700.0)}));
    s.edit("composite", |font| {
        let mut c = Component::new("A", 30.0, 40.0);
        c.info.alignment = Alignment::Disabled;
        font.glyph_mut("B")?.layers[0].shapes.push(Shape::Component(c));
        Ok(())
    })
    .unwrap();
    s
}

/// The matrix of the component of `B`.
fn placement(s: &Session) -> [f64; 6] {
    match &s.font().unwrap().glyph("B").unwrap().layers[0].shapes[0] {
        Shape::Component(c) => c.affine().as_coeffs(),
        other => panic!("not a component: {other:?}"),
    }
}

#[test]
fn a_string_that_scales_is_one_undo_step() {
    let mut s = composite();
    let start = font(&s);
    run(&mut s, "path.transformations", json!({"glyphs": ["A"], "string": "Transformations;ScaleX:50;Origin:4;"}));
    assert_eq!(nodes(&mut s, "A")[0][1].0 - nodes(&mut s, "A")[0][0].0, 100.0);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(font(&s), start, "the outline and the advance come back together");
}

#[test]
fn a_composite_and_its_base_transformed_together_are_each_transformed_once() {
    // About (0, 0) the offset halves with the base, whichever glyph comes first.
    for glyphs in [json!(["A", "B"]), json!(["B", "A"])] {
        let mut s = composite();
        run(&mut s, "path.transformations", json!({"glyphs": glyphs, "string": "Transformations;ScaleX:50;ScaleY:50;Origin:4;"}));
        assert_eq!(placement(&s), [1.0, 0.0, 0.0, 1.0, 15.0, 20.0], "{glyphs}");
        // About each glyph's own box centre, the component stays where it is over the smaller base.
        let mut s = composite();
        run(&mut s, "transform.scale", json!({"glyphs": glyphs, "x": 50}));
        assert_eq!(nodes(&mut s, "A")[0][0], (150.0, 175.0));
        assert_eq!(placement(&s), [1.0, 0.0, 0.0, 1.0, 30.0, 40.0], "{glyphs}");
    }
    // The composite alone takes the whole transformation.
    let mut s = composite();
    run(&mut s, "transform.scale", json!({"glyphs": ["B"], "x": 50, "origin": [0, 0]}));
    assert_eq!(placement(&s), [0.5, 0.0, 0.0, 0.5, 15.0, 20.0]);
}

#[test]
fn a_string_changes_the_sidebearings_of_a_composite_and_its_base_once() {
    for glyphs in [json!(["A", "B"]), json!(["B", "A"])] {
        let mut s = composite();
        run(&mut s, "path.transformations", json!({"glyphs": glyphs, "string": "Transformations;LSB:+20;Origin:4;"}));
        assert_eq!(nodes(&mut s, "A")[0][0].0, 120.0);
        assert_eq!(placement(&s)[4], 30.0, "{glyphs}: the base's own move shows in the composite");
    }
}

#[test]
fn locked_components_anchors_and_guides_are_not_transformed() {
    let mut s = composite();
    run(&mut s, "path.addPath", json!({"glyph": "B", "nodes": rect(0.0, 0.0, 100.0, 100.0)}));
    s.edit("lock", |font| {
        let mut b = font.glyph_mut("B")?;
        let l = &mut b.layers[0];
        if let Shape::Component(c) = &mut l.shapes[0] {
            c.info.locked = true;
        }
        let mut top = Anchor::new("top", 50.0, 100.0);
        top.info.locked = true;
        l.anchors = vec![top, Anchor::new("bottom", 50.0, 0.0)];
        l.info.guides.push(Guide { x: 10.0, locked: true, ..Default::default() });
        l.info.guides.push(Guide { x: 20.0, angle: 90.0, angle_locked: true, ..Default::default() });
        Ok(())
    })
    .unwrap();
    let start = font(&s);
    for (id, params) in [
        ("transform.rotateClockwise", json!({"glyph": "B", "shapes": [0, 1], "angle": 90})),
        ("transform.scale", json!({"glyph": "B", "anchors": ["top", "bottom"], "x": 50})),
        ("transform.mirrorVertical", json!({"glyph": "B", "guides": [{"scope": "local", "index": 0}]})),
        ("transform.rotateClockwise", json!({"glyph": "B", "guides": [{"scope": "local", "index": 1}], "angle": 10})),
        ("transform.alignLeft", json!({"glyph": "B", "shapes": [0, 1]})),
        ("path.alignSelection", json!({"glyph": "B", "points": [[1, 0], [1, 2], [1, 3]], "anchors": ["top"]})),
    ] {
        let e = s.execute(id, &params).unwrap_err().to_string();
        assert!(e.contains("locked"), "{id}: {e}");
        assert_eq!(font(&s), start, "{id} {params}");
    }
    // A guide that keeps its angle still moves, and a whole layer leaves what is locked in place.
    run(&mut s, "transform.mirrorHorizontal", json!({"glyph": "B", "guides": [{"scope": "local", "index": 1}], "origin": [0, 0]}));
    run(&mut s, "transform.mirrorHorizontal", json!({"glyph": "B", "origin": [0, 0]}));
    let l = &s.font().unwrap().glyph("B").unwrap().layers[0];
    // The whole layer takes its guides along: the second is mirrored back, the locked one stays.
    assert_eq!((l.info.guides[0].x, l.info.guides[1].x), (10.0, 20.0));
    assert_eq!((l.anchors[0].x, l.anchors[1].x), (50.0, -50.0));
    assert_eq!(placement(&s), [1.0, 0.0, 0.0, 1.0, 30.0, 40.0]);
    assert_eq!(nodes(&mut s, "B")[1][1].0, -100.0);
}

#[test]
fn aligning_moves_a_handle_shared_by_two_nodes_once() {
    let mut s = Session::with_document();
    let nodes_in = json!([{"x": 0, "y": 0}, {"x": 100, "y": 0}, {"x": 150, "y": 50, "type": "offcurve"}, {"x": 200, "y": 0, "type": "qcurve"}, {"x": 200, "y": 300}]);
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": nodes_in}));
    run(&mut s, "transform.alignLeft", json!({"glyph": "A", "points": [[0, 0], [0, 1], [0, 3]]}));
    // The handle goes with the first of its nodes, which moves by -100.
    assert_eq!(nodes(&mut s, "A")[0], [(0.0, 0.0), (0.0, 0.0), (50.0, 50.0), (0.0, 0.0), (200.0, 300.0)]);
}

/// The center of a box 101 wide and 300 high lies between two units. A quarter turn about it, which brings the box across the
/// axis, keeps its size, and the next one brings it back.
#[test]
fn a_quarter_turn_about_a_half_unit_keeps_the_size() {
    for id in ["transform.rotateClockwise", "transform.rotateCounterclockwise"] {
        let mut s = Session::with_document();
        run(&mut s, "path.addRectangle", json!({"glyph": "A", "x": 0, "y": 0, "width": 101, "height": 300}));
        let mut turned = || {
            run(&mut s, id, json!({"glyph": "A", "shapes": [0], "angle": 90}));
            let nodes = nodes(&mut s, "A").remove(0);
            let (xs, ys): (Vec<f64>, Vec<f64>) = nodes.into_iter().unzip();
            let ends = |v: &[f64]| (v.iter().copied().fold(f64::INFINITY, f64::min), v.iter().copied().fold(f64::NEG_INFINITY, f64::max));
            (ends(&xs), ends(&ys))
        };
        assert_eq!(turned(), ((-100.0, 200.0), (99.0, 200.0)), "{id}");
        assert_eq!(turned(), ((0.0, 101.0), (0.0, 300.0)), "{id}, twice");
    }
}

/// A base and its composite turned together: the component stays on its base, on the grid, though the center of both is between two
/// units.
#[test]
fn a_quarter_turn_of_a_base_and_its_composite_leaves_the_component_in_place() {
    let mut s = Session::with_document();
    run(&mut s, "path.addRectangle", json!({"glyph": "A", "x": 0, "y": 0, "width": 101, "height": 300}));
    s.edit("component", |font| {
        let mut c = Component::new("A", 0.0, 0.0);
        c.info.alignment = Alignment::Disabled;
        font.glyph_mut("B")?.layers[0].shapes.push(Shape::Component(c));
        Ok(())
    })
    .unwrap();
    run(&mut s, "transform.rotateClockwise", json!({"glyphs": ["A", "B"], "angle": 90}));
    assert_eq!(placement(&s), [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
}

#[test]
fn the_guides_of_a_letter_go_with_the_whole_letter() {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        let mut g = font.glyph_mut("A")?;
        let l = g.layer_mut("m01").unwrap();
        l.info.guides.push(Guide { x: 100.0, y: 50.0, ..Guide::default() });
        l.info.guides.push(Guide { x: 100.0, y: 50.0, locked: true, ..Guide::default() });
        Ok(())
    })
    .unwrap();
    s.execute("transform.scale", &json!({"glyph": "A", "x": 200, "origin": [0, 0]})).unwrap();
    let guides = &s.font().unwrap().glyph("A").unwrap().layer("m01").unwrap().info.guides;
    assert_eq!(guides.iter().map(|g| g.x).collect::<Vec<_>>(), [200.0, 100.0]);
}

/// Regular made smaller with Bold, then Bold with Regular, comes out as in the other order: the second blend takes the
/// first master as it was drawn.
#[test]
fn scaling_with_a_master_gives_the_same_letters_in_both_orders() {
    // An L with a stem and a foot, thin in one master and thick in the other.
    let l = |stem: f64, foot: f64| [(0.0, 0.0), (400.0, 0.0), (400.0, foot), (stem, foot), (stem, 700.0), (0.0, 700.0)];
    let scaled = |order: [usize; 2]| {
        let mut s = glyphcraft_engine::Session::with_document();
        let nodes: Vec<_> = l(80.0, 60.0).iter().map(|&(x, y)| serde_json::json!({"x": x, "y": y})).collect();
        s.execute("path.addPath", &serde_json::json!({"glyph": "L", "nodes": nodes, "closed": true})).unwrap();
        s.execute("font.master.add", &serde_json::json!({"name": "Bold"})).unwrap();
        s.edit("thicker", |font| {
            let mut glyph = font.glyph_mut("L")?;
            // A new master begins empty: it takes the first one's drawing, thickened.
            let drawn = glyph.layers[0].shapes.clone();
            glyph.layers[1].shapes = drawn;
            if let Some(glyphcraft_engine::model::Shape::Path(path)) = glyph.layers.get_mut(1).and_then(|layer| layer.shapes.first_mut()) {
                for (node, (x, y)) in path.nodes.iter_mut().zip(l(160.0, 120.0)) {
                    (node.x, node.y) = (x, y);
                }
            }
            Ok(())
        })
        .unwrap();
        let masters: Vec<String> = s.font().unwrap().masters.iter().map(|m| m.id.clone()).collect();
        for at in order {
            let with = serde_json::json!({"method": "master", "master": masters[1 - at]});
            let asked = serde_json::json!({"glyph": "L", "layer": masters[at], "x": 70, "y": 70, "strokes": with});
            s.execute("transform.scale", &asked).unwrap();
        }
        s.font().unwrap().glyph("L").unwrap().layers.clone()
    };
    let (first, second) = (scaled([0, 1]), scaled([1, 0]));
    assert_eq!(first, second);
    for layer in &first {
        let Some(glyphcraft_engine::model::Shape::Path(path)) = layer.shapes.first() else { panic!("no path") };
        let ys = path.nodes.iter().map(|n| n.y);
        assert_eq!(ys.clone().fold(f64::MIN, f64::max) - ys.fold(f64::MAX, f64::min), 490.0);
    }
}

/// Strokes of 150 % at the same size: a letter that is one stroke, and one built on it, get as much wider as the stroke, and keep
/// their sidebearings; with `width` only, and a mark without a width keeps none.
#[test]
fn the_advance_of_a_plain_bar_grows_with_its_stroke() {
    let heavier = |width: bool| {
        let mut s = glyphcraft_engine::Session::with_document();
        s.edit("letters", |font| {
            for (name, width) in [("I", 300.0), ("period", 200.0), ("H", 600.0), ("dotaccentcomb", 0.0), ("Idotaccent", 300.0)] {
                if font.glyph(name).is_none() {
                    font.add_glyph(name, vec![], width)?;
                }
                font.glyph_mut(name)?.layers[0].width = width;
            }
            let shapes = &mut font.glyph_mut("Idotaccent")?.layers[0].shapes;
            shapes.push(Shape::Component(Component::new("I", 0.0, 0.0)));
            shapes.push(Shape::Component(Component::new("dotaccentcomb", 150.0, 0.0)));
            Ok(())
        })
        .unwrap();
        let h =
            [(50, 0), (130, 0), (130, 320), (470, 320), (470, 0), (550, 0), (550, 700), (470, 700), (470, 380), (130, 380), (130, 700), (50, 700)];
        let drawings: [(&str, &[(i32, i32)]); 4] = [
            ("I", &[(110, 0), (190, 0), (190, 700), (110, 700)]),
            ("period", &[(50, 0), (150, 0), (150, 100), (50, 100)]),
            ("dotaccentcomb", &[(-50, 800), (50, 800), (50, 900), (-50, 900)]),
            ("H", &h),
        ];
        for (glyph, points) in drawings {
            let nodes: Vec<_> = points.iter().map(|(x, y)| serde_json::json!({"x": x, "y": y})).collect();
            s.execute("path.addPath", &serde_json::json!({"glyph": glyph, "nodes": nodes})).unwrap();
        }
        let strokes = serde_json::json!({"method": "medialAxis", "upright": 1.5, "level": 1.5});
        let glyphs = ["I", "period", "H", "dotaccentcomb", "Idotaccent"];
        s.execute("transform.scale", &serde_json::json!({"glyphs": glyphs, "x": 100, "width": width, "strokes": strokes})).unwrap();
        let font = s.font().unwrap();
        glyphs.map(|name| {
            let bounds = glyphcraft_geom::Shape::bounding_box(&font.outline(name, &font.masters[0].id).unwrap());
            (bounds.x0.round(), bounds.x1.round(), font.glyph(name).unwrap().layers[0].width)
        })
    };
    // Left, right and advance.
    assert_eq!(heavier(true), [(110.0, 230.0, 340.0), (50.0, 190.0, 240.0), (50.0, 550.0, 600.0), (-70.0, 70.0, 0.0), (100.0, 240.0, 340.0)]);
    assert_eq!(heavier(false), [(90.0, 210.0, 300.0), (30.0, 170.0, 200.0), (50.0, 550.0, 600.0), (-70.0, 70.0, 0.0), (80.0, 220.0, 300.0)]);
}
