//! Component edit commands on a font with two masters: the all-masters forms change every master
//! layer, the others only the layer they address, a locked component refuses its edits, a missing
//! base glyph is refused, and each command is one undo step. The single-master cases are tested
//! inline in `cmd/component.rs`, `cmd/related.rs` and in `component_instance.rs`.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Anchor, Component, Shape};
use glyphcraft_testkit::rect;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn run_err(s: &mut Session, id: &str, p: Value) -> String {
    let before = glyphcraft_testkit::snapshot(s);
    let e = s.execute(id, &p).err().unwrap_or_else(|| panic!("{id} {p} succeeded")).to_string();
    assert_eq!(glyphcraft_testkit::snapshot(s), before, "{id} {p} failed but changed the session");
    e
}

/// The fonts of the session, for comparing before and after (the journal and undo stacks differ).
fn fonts(s: &Session) -> Value {
    serde_json::to_value(s.font().unwrap()).unwrap()
}

fn undo_steps(s: &Session) -> usize {
    s.doc().unwrap().history.undo.len()
}

/// Runs `id`, checks it was exactly one undo step and that undo gives the session back, then
/// runs it again and returns its result.
fn one_step(s: &mut Session, id: &str, p: Value) -> Value {
    let before = fonts(s);
    let steps = undo_steps(s);
    let out = run(s, id, p.clone());
    assert_eq!(undo_steps(s), steps + 1, "{id} is one undo step");
    run(s, "edit.undo", json!({}));
    assert_eq!(fonts(s), before, "{id} undone");
    assert_eq!(run(s, id, p), out, "{id} again");
    out
}

/// Two masters: Regular and Bold. `A` has a box and the anchors `top` at (300, 700) in Regular
/// and (340, 720) in Bold; `acutecomb` and `brevecomb` carry `_top` at (0, 500) and `top`; `Aacute`
/// (U+00C1) is empty, `Acomp` holds `A` and `acutecomb`, `B` holds a path and two components of
/// `A`, placed by hand.
fn session() -> (Session, [String; 2]) {
    let mut s = Session::with_document();
    run(&mut s, "font.axes.add", json!({}));
    run(&mut s, "font.master.add", json!({"name": "Bold"}));
    let ids = {
        let m = &s.font().unwrap().masters;
        assert_eq!(m.len(), 2);
        [m[0].id.clone(), m[1].id.clone()]
    };
    for (name, cp) in [("acutecomb", 0x301), ("brevecomb", 0x306), ("Aacute", 0xC1)] {
        run(&mut s, "glyph.newGlyph", json!({"name": name, "unicodes": [cp]}));
    }
    s.edit("fixture", |f| {
        let mut g = f.glyph_mut("A")?;
        for (i, l) in g.layers.iter_mut().enumerate() {
            let d = if i == 1 { (40.0, 20.0) } else { (0.0, 0.0) };
            l.anchors.push(Anchor::new("top", 300.0 + d.0, 700.0 + d.1));
        }
        drop(g);
        for name in ["acutecomb", "brevecomb"] {
            let mut g = f.glyph_mut(name)?;
            for l in g.layers.iter_mut() {
                // The mark's anchors are the same in both masters.
                l.anchors.push(Anchor::new("_top", 0.0, 500.0));
                l.anchors.push(Anchor::new("top", 0.0, 800.0));
            }
        }
        Ok(())
    })
    .unwrap();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(20.0, 0.0, 580.0, 700.0)}));
    run(&mut s, "path.addPath", json!({"glyph": "A", "layer": ids[1], "nodes": rect(30.0, 0.0, 600.0, 720.0)}));
    // `Acomp`: its components stay aligned.
    run(&mut s, "glyph.newGlyph", json!({"name": "Acomp"}));
    run(&mut s, "glyph.setComponents", json!({"glyph": "Acomp", "components": ["A", "acutecomb"]}));
    run(&mut s, "glyph.setComponents", json!({"glyph": "Acomp", "layer": ids[1], "components": ["A", "acutecomb"]}));
    // `B`: a path and two components placed by hand on both layers.
    s.edit("manual", |f| {
        let mut b = f.glyph_mut("B")?;
        for l in b.layers.iter_mut() {
            l.shapes.push(Shape::Path(glyphcraft_engine::model::Path::rect(0.0, 0.0, 10.0, 10.0)));
            l.shapes.push(Shape::Component(Component::new("A", 10.0, 20.0)));
            l.shapes.push(Shape::Component(Component::new("A", 100.0, 200.0)));
        }
        Ok(())
    })
    .unwrap();
    (s, ids)
}

fn comp(s: &Session, glyph: &str, layer: &str, i: usize) -> Component {
    match s.font().unwrap().glyph(glyph).unwrap().layer(layer).unwrap().shapes.get(i) {
        Some(Shape::Component(c)) => c.clone(),
        other => panic!("{glyph}/{layer} shape {i} is {other:?}"),
    }
}

fn offset(c: &Component) -> (f64, f64) {
    let k = c.affine().as_coeffs();
    (k[4], k[5])
}

fn names(s: &Session, glyph: &str, layer: &str) -> Vec<String> {
    s.font()
        .unwrap()
        .glyph(glyph)
        .unwrap()
        .layer(layer)
        .unwrap()
        .shapes
        .iter()
        .map(|sh| match sh {
            Shape::Component(c) => c.glyph.clone(),
            _ => "<path>".into(),
        })
        .collect()
}

#[test]
fn create_composite_all_masters_builds_every_master_layer_and_places_marks_on_each_masters_anchor() {
    let (mut s, ids) = session();
    run(&mut s, "path.addPath", json!({"glyph": "Aacute", "nodes": rect(0.0, 0.0, 10.0, 10.0)}));
    run(&mut s, "path.addPath", json!({"glyph": "Aacute", "layer": ids[1], "nodes": rect(0.0, 0.0, 10.0, 10.0)}));

    let out = one_step(&mut s, "glyph.createCompositeAllMasters", json!({"glyph": "Aacute"}));
    assert_eq!(out["glyphs"][0]["components"], json!(["A", "acutecomb"]));
    for id in &ids {
        assert_eq!(names(&s, "Aacute", id), ["A", "acutecomb"], "the paths are replaced on {id}");
    }
    assert_eq!(offset(&comp(&s, "Aacute", &ids[0], 1)), (300.0, 200.0));
    assert_eq!(offset(&comp(&s, "Aacute", &ids[1], 1)), (340.0, 220.0), "the Bold mark sits on the Bold anchor");

    // The one-layer form changes only the layer it addresses.
    let (mut s, ids) = session();
    run(&mut s, "path.addPath", json!({"glyph": "Aacute", "layer": ids[1], "nodes": rect(0.0, 0.0, 10.0, 10.0)}));
    run(&mut s, "glyph.createComposite", json!({"glyph": "Aacute"}));
    assert_eq!(names(&s, "Aacute", &ids[0]), ["A", "acutecomb"]);
    assert_eq!(names(&s, "Aacute", &ids[1]), ["<path>"], "Bold keeps its path");
}

#[test]
fn create_composite_all_masters_leaves_out_a_letter_it_cannot_build() {
    let (mut s, ids) = session();
    run(&mut s, "glyph.newGlyph", json!({"name": "ornament.odd"}));
    let e = run_err(&mut s, "glyph.createCompositeAllMasters", json!({"glyphs": ["ornament.odd"]}));
    assert!(e.contains("ornament.odd"), "{e}");
    let out = one_step(&mut s, "glyph.createCompositeAllMasters", json!({"glyphs": ["ornament.odd", "Aacute"]}));
    assert_eq!(out["notComposed"][0]["glyph"], json!("ornament.odd"), "{out}");
    for id in &ids {
        assert_eq!((names(&s, "Aacute", id), names(&s, "ornament.odd", id).len()), (vec!["A".to_string(), "acutecomb".to_string()], 0));
    }
}

#[test]
fn add_component_all_masters_appends_to_every_master_layer() {
    let (mut s, ids) = session();
    let out = one_step(&mut s, "glyph.addComponentAllMasters", json!({"glyph": "C", "component": "A"}));
    assert_eq!(out["layers"], json!([ids[0], ids[1]]));
    assert_eq!(out["base"], json!("A"));
    for id in &ids {
        assert_eq!(names(&s, "C", id), ["A"], "{id}");
    }

    // The addressed layer's index comes back; the plain form touches only that layer.
    let out = run(&mut s, "glyph.addComponentAllMasters", json!({"glyph": "C", "layer": ids[1], "component": "U+0301"}));
    assert_eq!(out["shape"], json!(1));
    assert_eq!(names(&s, "C", &ids[0]), ["A", "acutecomb"]);
    assert_eq!(names(&s, "C", &ids[1]), ["A", "acutecomb"]);
    run(&mut s, "glyph.addComponent", json!({"glyph": "C", "layer": ids[1], "component": "brevecomb"}));
    assert_eq!(names(&s, "C", &ids[0]), ["A", "acutecomb"]);
    assert_eq!(names(&s, "C", &ids[1]), ["A", "acutecomb", "brevecomb"]);

    // A missing base glyph and a cycle are refused and change no layer.
    let e = run_err(&mut s, "glyph.addComponentAllMasters", json!({"glyph": "C", "component": "nosuchglyph"}));
    assert!(e.contains("nosuchglyph"), "{e}");
    run_err(&mut s, "glyph.addComponentAllMasters", json!({"glyph": "A", "component": "Acomp"}));
    run_err(&mut s, "glyph.addComponentAllMasters", json!({"glyph": "A", "component": "A"}));
}

#[test]
fn set_components_changes_only_the_addressed_layer() {
    let (mut s, ids) = session();
    one_step(&mut s, "glyph.setComponents", json!({"glyph": "Acomp", "layer": ids[1], "components": ["A"]}));
    assert_eq!(names(&s, "Acomp", &ids[1]), ["A"]);
    assert_eq!(names(&s, "Acomp", &ids[0]), ["A", "acutecomb"], "Regular keeps its marks");

    let e = run_err(&mut s, "glyph.setComponents", json!({"glyph": "Acomp", "components": ["nosuchglyph"]}));
    assert!(e.contains("nosuchglyph"), "{e}");
    run_err(&mut s, "glyph.setComponents", json!({"glyph": "A", "components": ["Acomp"]}));
    run_err(&mut s, "glyph.setComponents", json!({"glyph": "Acomp", "layer": "nolayer", "components": ["A"]}));
}

#[test]
fn component_move_changes_the_addressed_layer_and_refuses_locked_components() {
    let (mut s, ids) = session();
    // Shapes 1 and 2 of B are the components; 0 is a path.
    let out = one_step(&mut s, "component.move", json!({"glyph": "B", "layer": ids[1], "components": [1, 2], "dx": 5, "dy": -3}));
    assert_eq!(out["moved"], json!([1, 2]));
    assert_eq!(offset(&comp(&s, "B", &ids[1], 1)), (15.0, 17.0));
    assert_eq!(offset(&comp(&s, "B", &ids[1], 2)), (105.0, 197.0));
    assert_eq!(offset(&comp(&s, "B", &ids[0], 1)), (10.0, 20.0), "Regular stays");

    // Without `components` every component of the layer moves, the path does not.
    let (mut s, ids) = session();
    run(&mut s, "component.move", json!({"glyph": "B", "dy": 10}));
    assert_eq!(offset(&comp(&s, "B", &ids[0], 1)), (10.0, 30.0));
    assert_eq!(offset(&comp(&s, "B", &ids[0], 2)), (100.0, 210.0));
    assert_eq!(offset(&comp(&s, "B", &ids[1], 1)), (10.0, 20.0));

    // A locked component refuses and nothing, not even the unlocked one beside it, moves.
    run(&mut s, "component.lock", json!({"glyph": "B", "components": [2]}));
    let e = run_err(&mut s, "component.move", json!({"glyph": "B", "components": [1, 2], "dx": 5}));
    assert!(e.contains("locked"), "{e}");
    // Aligned targets are refused too.
    let e = run_err(&mut s, "component.move", json!({"glyph": "Acomp", "components": [1], "dx": 5}));
    assert!(e.contains("aligned"), "{e}");
}

#[test]
fn lock_and_unlock_are_one_step_each_and_affect_only_the_addressed_layer() {
    let (mut s, ids) = session();
    let out = one_step(&mut s, "component.lock", json!({"glyph": "B", "layer": ids[1], "components": [1]}));
    assert_eq!(out["components"], json!([1]));
    assert!(comp(&s, "B", &ids[1], 1).info.locked);
    assert!(!comp(&s, "B", &ids[1], 2).info.locked);
    assert!(!comp(&s, "B", &ids[0], 1).info.locked, "Regular stays unlocked");

    one_step(&mut s, "component.unlock", json!({"glyph": "B", "layer": ids[1], "components": [1]}));
    assert!(!comp(&s, "B", &ids[1], 1).info.locked);

    // A locked component refuses a move on its layer only.
    run(&mut s, "component.lock", json!({"glyph": "B", "layer": ids[1]}));
    run_err(&mut s, "component.move", json!({"glyph": "B", "layer": ids[1], "components": [2], "dx": 1}));
    run(&mut s, "component.move", json!({"glyph": "B", "layer": ids[0], "components": [2], "dx": 1}));
    assert_eq!(offset(&comp(&s, "B", &ids[0], 2)), (101.0, 200.0));

    // The aligned marks of `Acomp` cannot be locked; a path is not a component.
    let e = run_err(&mut s, "component.lock", json!({"glyph": "Acomp", "components": [1]}));
    assert!(e.contains("aligned"), "{e}");
    run_err(&mut s, "component.lock", json!({"glyph": "B", "components": [0]}));
}

#[test]
fn set_anchor_and_set_base_glyph_change_the_addressed_layer() {
    let (mut s, ids) = session();
    // Give the mark in `Acomp` a second anchor name to choose between, on both masters.
    s.edit("alt anchor", |f| {
        let mut g = f.glyph_mut("A")?;
        for l in g.layers.iter_mut() {
            l.anchors.push(Anchor::new("top_viet", 360.0, 700.0));
        }
        Ok(())
    })
    .unwrap();
    let out = one_step(&mut s, "component.setAnchor", json!({"glyph": "Acomp", "layer": ids[1], "component": 1, "anchor": "top_viet"}));
    assert_eq!(out["anchor"], json!("top_viet"));
    assert_eq!(comp(&s, "Acomp", &ids[1], 1).info.anchor.as_deref(), Some("top_viet"));
    assert_eq!(comp(&s, "Acomp", &ids[0], 1).info.anchor, None, "Regular keeps its anchor choice");

    let out = one_step(&mut s, "component.setBaseGlyph", json!({"glyph": "Acomp", "layer": ids[1], "component": 1, "base": "brevecomb"}));
    assert_eq!(out["base"], json!("brevecomb"));
    assert_eq!(comp(&s, "Acomp", &ids[1], 1).glyph, "brevecomb");
    assert_eq!(comp(&s, "Acomp", &ids[0], 1).glyph, "acutecomb", "Regular keeps its mark");
}

#[test]
fn copy_transformation_follows_the_layer_of_each_target_and_is_one_step() {
    let (mut s, ids) = session();
    run(&mut s, "component.setTransform", json!({"glyph": "B", "layer": ids[1], "component": 1, "x": 40, "y": 50, "scaleX": 50, "scaleY": 80}));
    // `layer` defaults to the source layer for each target.
    let out = one_step(
        &mut s,
        "component.copyTransformation",
        json!({"glyph": "B", "layer": ids[1], "component": 1, "to": [{"components": [2]}, {"layer": ids[0], "components": [2]}]}),
    );
    assert_eq!(out["targets"][0]["layer"], json!(ids[1]));
    assert_eq!(out["targets"][1]["layer"], json!(ids[0]));
    let want = comp(&s, "B", &ids[1], 1).transform;
    assert_eq!(comp(&s, "B", &ids[1], 2).transform, want);
    assert_eq!(comp(&s, "B", &ids[0], 2).transform, want, "an explicit layer is honoured");
    assert_eq!(offset(&comp(&s, "B", &ids[0], 1)), (10.0, 20.0), "other components stay");

    // A locked target refuses the whole command, the unlocked ones too.
    run(&mut s, "component.lock", json!({"glyph": "B", "layer": ids[0], "components": [2]}));
    let e = run_err(
        &mut s,
        "component.copyTransformation",
        json!({"glyph": "B", "layer": ids[1], "component": 1, "to": [{"components": [1]}, {"layer": ids[0], "components": [2]}]}),
    );
    assert!(e.contains("locked"), "{e}");
    run_err(&mut s, "component.copyTransformation", json!({"glyph": "B", "layer": ids[1], "component": 0, "to": [{"components": [1]}]}));
}

#[test]
fn set_instance_location_pins_a_component_to_a_master_in_one_step() {
    let (mut s, ids) = session();
    let out = one_step(&mut s, "component.setInstanceLocation", json!({"glyph": "B", "layer": ids[0], "component": 1, "layerName": "Bold"}));
    assert_eq!(out["pinned"], json!(ids[1]));
    assert_eq!(comp(&s, "B", &ids[0], 1).info.master_id.as_deref(), Some(ids[1].as_str()));
    assert_eq!(comp(&s, "B", &ids[1], 1).info.master_id, None, "the other layer's component is not pinned");

    let out = run(&mut s, "component.setInstanceLocation", json!({"glyph": "B", "layer": ids[0], "component": 1}));
    assert_eq!(out["pinned"], Value::Null, "no pin and no location takes the pin away");
    run_err(&mut s, "component.setInstanceLocation", json!({"glyph": "B", "layer": ids[0], "component": 0, "layerName": "Bold"}));
    run_err(&mut s, "component.setInstanceLocation", json!({"glyph": "B", "layer": ids[0], "component": 1, "layerName": "nolayer"}));
}

/// `Aacute` is built with the acute in both masters, `aacute` as well, and `Acomp` is locked. The acute is drawn: a form without
/// a drawing is given to no letter.
#[test]
fn a_form_for_capitals_is_a_copy_that_the_capitals_built_with_the_mark_take_in_every_master() {
    let (mut s, _) = session();
    run(&mut s, "glyph.newGlyph", json!({"name": "aacute", "unicodes": [0xE1]}));
    // No table of glyphs has these two; the letters they are built of tell.
    run(&mut s, "glyph.newGlyph", json!({"name": "IJacute"}));
    run(&mut s, "glyph.newGlyph", json!({"name": "ijacute"}));
    s.edit("built", |f| {
        for l in f.glyph_mut("acutecomb")?.layers.iter_mut() {
            l.shapes.push(Shape::Path(glyphcraft_engine::model::Path::rect(-50.0, 550.0, 50.0, 700.0)));
        }
        for name in ["Aacute", "aacute", "Acomp"] {
            let mut g = f.glyph_mut(name)?;
            g.info.case = (name == "Acomp").then(|| "upper".to_string());
            g.info.locked = name == "Acomp";
            for l in g.layers.iter_mut() {
                l.shapes = ["A", "acutecomb"].map(|part| Shape::Component(Component::new(part, 10.0, 20.0))).to_vec();
            }
        }
        for (name, letter) in [("IJacute", "A"), ("ijacute", "aacute")] {
            for l in f.glyph_mut(name)?.layers.iter_mut() {
                l.shapes = [letter, "acutecomb"].map(|part| Shape::Component(Component::new(part, 10.0, 20.0))).to_vec();
            }
        }
        Ok(())
    })
    .unwrap();
    let marks = |s: &Session, name: &str| -> Vec<String> {
        let of = |shape: &Shape| if let Shape::Component(c) = shape { Some(c.glyph.clone()) } else { None };
        s.font().unwrap().glyph(name).unwrap().layers.iter().filter_map(|l| l.shapes.iter().filter_map(of).nth(1)).collect()
    };
    let out = one_step(&mut s, "glyph.addFormForCapitals", json!({"glyphs": ["acutecomb"]}));
    assert_eq!((&out["glyphs"], &out["skipped"][0]["glyph"]), (&json!(["acutecomb.case"]), &json!("Acomp")));
    let mut capitals: Vec<&str> = out["capitals"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    capitals.sort_unstable();
    assert_eq!(capitals, ["Aacute", "IJacute"]);
    for name in capitals {
        assert_eq!(marks(&s, name), ["acutecomb.case"; 2], "{name}");
    }
    assert_eq!(marks(&s, "ijacute"), ["acutecomb"; 2]);
    assert_eq!((marks(&s, "aacute"), marks(&s, "Acomp")), (vec!["acutecomb".to_string(); 2], vec!["acutecomb".to_string(); 2]));
    let anchors = |s: &Session, name: &str| s.font().unwrap().glyph(name).unwrap().layers[1].anchors.len();
    assert_eq!(anchors(&s, "acutecomb.case"), anchors(&s, "acutecomb"));
    run_err(&mut s, "glyph.addFormForCapitals", json!({"glyphs": ["acutecomb"]}));
    run_err(&mut s, "glyph.addFormForCapitals", json!({"glyphs": ["acutecomb.case"]}));
    run_err(&mut s, "glyph.addFormForCapitals", json!({"glyphs": ["A"]}));
}

/// A second Same Change adds only what was done since the first, whichever glyphs and masters that one reached.
#[test]
fn the_same_change_reaches_every_glyph_and_master_once() {
    let mut s = Session::with_document();
    run(&mut s, "font.axes.add", json!({}));
    run(&mut s, "font.master.add", json!({"name": "Bold"}));
    let ids: Vec<String> = s.font().unwrap().masters.iter().map(|m| m.id.clone()).collect();
    run(&mut s, "glyph.newGlyph", json!({"name": "acutecomb"}));
    for (glyph, (y0, y1)) in [("a", (0, 500)), ("e", (0, 500)), ("o", (0, 500)), ("acutecomb", (550, 700))] {
        let nodes = json!([{"x": 100, "y": y0}, {"x": 400, "y": y0}, {"x": 400, "y": y1}, {"x": 100, "y": y1}]);
        for id in &ids {
            run(&mut s, "path.addPath", json!({"glyph": glyph, "layer": id, "nodes": nodes}));
        }
    }
    for base in ["a", "e", "o"] {
        let glyph = format!("{base}acute");
        run(&mut s, "glyph.newGlyph", json!({"name": glyph}));
        run(&mut s, "glyph.addComponentAllMasters", json!({"glyph": glyph, "component": base}));
        run(&mut s, "glyph.addComponentAllMasters", json!({"glyph": glyph, "component": "acutecomb"}));
    }
    let lower = |s: &mut Session, dy: i32| run(s, "component.move", json!({"glyph": "aacute", "components": [1], "dy": dy}));
    let same = |s: &mut Session, more: Value| {
        let mut params = json!({"glyph": "aacute", "component": 1});
        params.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        run(s, "component.sameChange", params)
    };
    let heights = |s: &mut Session, glyph: &str| -> Vec<Value> {
        let of = |id: &String| run(s, "component.describe", json!({"glyph": glyph, "layer": id, "shapes": [1]}))["component"]["y"].clone();
        ids.iter().map(of).collect()
    };
    lower(&mut s, -30);
    same(&mut s, json!({"glyphs": ["eacute"]}));
    lower(&mut s, -5);
    assert_eq!(same(&mut s, json!({}))["glyphs"], json!(["eacute", "oacute"]));
    assert_eq!((heights(&mut s, "eacute"), heights(&mut s, "oacute")), (vec![json!(-35.0), json!(0.0)], vec![json!(-35.0), json!(0.0)]));
    assert_eq!(same(&mut s, json!({}))["glyphs"], json!([]), "both have it");
    same(&mut s, json!({"allMasters": true}));
    for glyph in ["aacute", "eacute", "oacute"] {
        assert_eq!(heights(&mut s, glyph), [json!(-35.0), json!(-35.0)], "{glyph}");
    }
}
