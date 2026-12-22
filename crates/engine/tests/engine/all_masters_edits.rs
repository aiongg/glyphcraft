//! `glyph.setAnchorsForAllMasters` across several glyphs and masters (H5.test.5). The node commands
//! "in All Masters" are covered with their skipped layers in `match_layers.rs`. Match Moves
//! (`matchLayers` of `selection.move` and of the corner add command) is covered at the end.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Font, Layer, Node, NodeKind, Path, Shape};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn font_json(s: &Session) -> Value {
    serde_json::to_value(s.doc().unwrap().font.as_ref()).unwrap()
}

/// Glyphs `A`, `B` and `C` with a rectangle on the masters `m01` and `m02`; `C` only has it on `m01`.
fn session() -> Session {
    let mut s = Session::with_document();
    s.edit("fixture", |f: &mut Font| {
        let mut m = f.default_master()?.clone();
        m.id = "m02".into();
        m.name = "Bold".into();
        Arc::make_mut(&mut f.masters).push(m);
        for name in ["A", "B", "C"] {
            let mut g = f.glyph_mut(name)?;
            g.layers[0].shapes.push(Shape::Path(Path::rect(100.0, 0.0, 500.0, 700.0)));
            if name != "C" {
                let mut l = Layer::new("m02", 600.0);
                l.shapes.push(Shape::Path(Path::rect(100.0, 0.0, 500.0, 700.0)));
                g.layers.push(l);
            }
        }
        Ok(())
    })
    .unwrap();
    s
}

fn anchor_names(s: &Session, glyph: &str, layer: &str) -> Vec<String> {
    let g = s.font().unwrap().glyph(glyph).unwrap();
    g.layers.iter().find(|l| l.id == layer).map(|l| l.anchors.iter().map(|a| a.name.clone()).collect()).unwrap_or_default()
}

#[test]
fn set_anchors_for_all_masters_covers_every_glyph_and_master_in_one_undo_step() {
    let mut s = session();
    let before = font_json(&s);
    run(&mut s, "glyph.toggleLocked", json!({"glyph": "B", "locked": true}));
    let locked = font_json(&s);
    let r = run(&mut s, "glyph.setAnchorsForAllMasters", json!({"glyphs": ["A", "B", "C"]}));
    assert_eq!(r["glyphs"], json!(["A", "C"]), "{r}");
    assert_eq!(r["skipped"][0]["glyph"], "B", "{r}");
    assert!(r["added"].as_u64().unwrap() >= 6, "at least top and bottom on three layers: {r}");
    for layer in ["m01", "m02"] {
        let names = anchor_names(&s, "A", layer);
        assert!(names.contains(&"top".to_string()) && names.contains(&"bottom".to_string()), "A {layer}: {names:?}");
        assert!(anchor_names(&s, "B", layer).is_empty(), "the locked glyph is untouched on {layer}");
    }
    assert!(!anchor_names(&s, "C", "m01").is_empty(), "C has its one master layer set");
    assert_eq!(anchor_names(&s, "A", "m01"), anchor_names(&s, "A", "m02"), "the masters get the same set");
    // Running it again adds nothing to a layer that has the defaults.
    let done = font_json(&s);
    let again = run(&mut s, "glyph.setAnchorsForAllMasters", json!({"glyph": "A"}));
    assert_eq!(again["added"], 0, "{again}");
    assert_eq!(font_json(&s), done);
    // One undo takes back the run that added the anchors (a run that changed nothing may leave a step of its own).
    for _ in 0..2 {
        if font_json(&s) != locked {
            run(&mut s, "edit.undo", json!({}));
        }
    }
    assert_eq!(font_json(&s), locked, "undo takes the anchors back");
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(font_json(&s), before);
}

#[test]
fn set_anchors_for_all_masters_refuses_a_locked_glyph_named_alone_and_a_layer_choice() {
    let mut s = session();
    run(&mut s, "glyph.toggleLocked", json!({"glyph": "A", "locked": true}));
    let before = font_json(&s);
    let e = s.execute("glyph.setAnchorsForAllMasters", &json!({"glyph": "A"})).unwrap_err().to_string();
    assert!(e.contains("locked") || e.contains('A'), "{e}");
    let e = s.execute("glyph.setAnchorsForAllMasters", &json!({"glyph": "C", "layer": "m01"})).unwrap_err().to_string();
    assert!(e.contains("every master layer"), "{e}");
    let e = s.execute("glyph.setAnchorsForAllMasters", &json!({"glyph": "Nope"})).unwrap_err().to_string();
    assert!(!e.is_empty());
    assert_eq!(font_json(&s), before, "a refused command changes nothing");
}

/// Glyph `A` on three masters: `m01` and `m02` with the same rectangle, `m03` with a triangle.
/// Returns the session and the first master's id.
fn three_masters() -> (Session, String) {
    let mut s = session();
    let first = s.font().unwrap().default_master().unwrap().id.clone();
    s.edit("third master", |f: &mut Font| {
        let mut m = f.default_master()?.clone();
        m.id = "m03".into();
        m.name = "Black".into();
        Arc::make_mut(&mut f.masters).push(m);
        let mut g = f.glyph_mut("A")?;
        let mut l = Layer::new("m03", 600.0);
        let nodes = vec![Node::new(0.0, 0.0, NodeKind::Line), Node::new(300.0, 0.0, NodeKind::Line), Node::new(150.0, 300.0, NodeKind::Line)];
        l.shapes.push(Shape::Path(Path::new(true, nodes)));
        g.layers.push(l);
        Ok(())
    })
    .unwrap();
    (s, first)
}

fn node_at(s: &Session, layer: &str, shape: usize, node: usize) -> (f64, f64) {
    let g = s.font().unwrap().glyph("A").unwrap();
    let l = g.layers.iter().find(|l| l.id == layer).unwrap();
    let Shape::Path(p) = &l.shapes[shape] else { panic!("shape {shape} is not a path") };
    (p.nodes[node].x, p.nodes[node].y)
}

#[test]
fn match_moves_moves_a_node_on_every_compatible_master_in_one_undo_step() {
    let (mut s, first) = three_masters();
    let before = font_json(&s);
    let (x1, y1) = node_at(&s, &first, 0, 1);
    let (x2, y2) = node_at(&s, "m02", 0, 1);
    let triangle = node_at(&s, "m03", 0, 1);
    let r = run(&mut s, "selection.move", json!({"glyph": "A", "points": [[0, 1]], "dx": 10, "dy": 0, "matchLayers": true}));
    assert_eq!(node_at(&s, &first, 0, 1), (x1 + 10.0, y1));
    assert_eq!(node_at(&s, "m02", 0, 1), (x2 + 10.0, y2));
    assert_eq!(node_at(&s, "m03", 0, 1), triangle, "the incompatible master stays");
    assert_eq!(r["matched"], json!([{"glyph": "A", "layer": "m02"}]));
    let skipped = r["skipped"].as_array().unwrap();
    assert_eq!(skipped.len(), 1, "{r}");
    assert_eq!(skipped[0]["layer"], "m03");

    run(&mut s, "edit.undo", json!({}));
    assert_eq!(font_json(&s), before, "one undo restores both masters");
    run(&mut s, "selection.move", json!({"glyph": "A", "points": [[0, 1]], "dx": 10, "dy": 0}));
    assert_eq!(node_at(&s, "m02", 0, 1), (x2, y2), "without matchLayers only the edited master moves");
}

#[test]
fn a_matched_duplicate_copies_the_path_and_its_corner_on_every_compatible_master_in_one_undo_step() {
    let (mut s, first) = three_masters();
    run(&mut s, "glyph.newGlyph", json!({"name": "_corner.one"}));
    run(&mut s, "cornerComponent.add", json!({"glyph": "A", "points": [[0, 1]], "corner": "_corner.one", "matchLayers": true}));
    // The second master's outline lies elsewhere, so that the copies differ too.
    run(&mut s, "selection.move", json!({"glyph": "A", "layer": "m02", "shapes": [0], "dx": 35, "dy": 0}));
    let before = font_json(&s);
    let counts = |s: &Session| -> Vec<(usize, usize)> {
        let g = s.font().unwrap().glyph("A").unwrap();
        [first.as_str(), "m02", "m03"]
            .iter()
            .map(|id| g.layers.iter().find(|l| l.id == *id).map(|l| (l.shapes.len(), l.info.hints.len())).unwrap())
            .collect()
    };
    let old = counts(&s);
    let all: Vec<[usize; 2]> = (0..4).map(|n| [0, n]).collect();
    let r = run(&mut s, "selection.move", json!({"glyph": "A", "points": all, "dx": 10, "dy": 20, "duplicate": true, "matchLayers": true}));
    assert_eq!(r["matched"], json!([{"glyph": "A", "layer": "m02"}]));
    assert_eq!(r["skipped"][0]["layer"], "m03", "{r}");
    let new = counts(&s);
    assert_eq!((new[0], new[1], new[2]), ((old[0].0 + 1, old[0].1 + 1), (old[1].0 + 1, old[1].1 + 1), old[2]));
    let copy = old[0].0;
    assert_eq!(r["selection"]["points"][0], json!([copy, 0]), "the copy is selected");
    for layer in [first.as_str(), "m02"] {
        let (x, y) = node_at(&s, layer, 0, 2);
        assert_eq!(node_at(&s, layer, copy, 2), (x + 10.0, y + 20.0), "{layer}: the copy lies beside its own original");
    }
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(font_json(&s), before, "one undo takes both copies back");
}

#[test]
fn match_layers_puts_a_corner_on_every_compatible_master() {
    let (mut s, first) = three_masters();
    run(&mut s, "glyph.newGlyph", json!({"name": "_corner.one"}));
    let r = run(&mut s, "cornerComponent.add", json!({"glyph": "A", "points": [[0, 1]], "corner": "_corner.one", "matchLayers": true}));
    assert_eq!(r["matched"], json!([{"glyph": "A", "layer": "m02"}]));
    let hints = |layer: &str| {
        let g = s.font().unwrap().glyph("A").unwrap();
        g.layers.iter().find(|l| l.id == layer).unwrap().info.hints.clone()
    };
    assert_eq!(hints(&first).len(), 1);
    assert_eq!(hints("m02"), hints(&first), "the same corner on the same node");
    assert!(hints("m03").is_empty());
}

/// Extra nodes stay on the edited layer, so a call with nothing else reports no matched layer.
#[test]
fn match_layers_reports_no_layer_for_a_corner_on_an_extra_node() {
    let mut s = session();
    run(&mut s, "glyph.newGlyph", json!({"name": "_corner.one"}));
    s.edit("bar", |f| {
        let mut g = f.glyph_mut("A")?;
        for l in &mut g.layers {
            l.shapes.push(Shape::Path(Path::rect(0.0, 300.0, 600.0, 400.0)));
        }
        Ok(())
    })
    .unwrap();
    let r = run(&mut s, "cornerComponent.add", json!({"glyph": "A", "extraNodes": [[100, 300]], "corner": "_corner.one", "matchLayers": true}));
    assert_eq!(r["added"], 1, "{r}");
    assert!(r["matched"].as_array().is_none_or(Vec::is_empty), "{r}");
    let g = s.font().unwrap().glyph("A").unwrap();
    assert_eq!(g.layers.iter().map(|l| l.info.hints.len()).collect::<Vec<_>>(), [1, 0]);
}
