//! Revert Glyph, Copy Layer to Layer, Paste After and Compare Layers (M13.44).
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Anchor, Component, Image, Layer, Path, Shape};
use glyphcraft_model::corner::CornerHint;
use glyphcraft_testkit::snapshot;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn layer(s: &Session, glyph: &str, id: &str) -> Layer {
    s.font().unwrap().glyph(glyph).unwrap().layers.iter().find(|l| l.id == id).unwrap().clone()
}

fn xs(shape: &Shape) -> Vec<f64> {
    match shape {
        Shape::Path(p) => p.nodes.iter().map(|n| n.x).collect(),
        other => panic!("not a path: {other:?}"),
    }
}

/// Adds a non-master layer `bk` of master `m01` to `glyph`, holding `shapes`.
fn add_backup(s: &mut Session, glyph: &str, shapes: Vec<Shape>) {
    s.edit("setup", |font| {
        let mut l = Layer::new("m01", 600.0);
        l.id = "bk".into();
        l.shapes = shapes;
        font.glyph_mut(glyph)?.layers.push(l);
        Ok(())
    })
    .unwrap();
}

#[test]
fn revert_glyph_restores_one_glyph_and_keeps_other_unsaved_edits() {
    let mut s = Session::with_document();
    let saved_a = layer(&s, "A", "m01");
    s.edit("draw", |font| {
        for name in ["A", "B"] {
            let mut g = font.glyph_mut(name)?;
            let l = g.layer_mut("m01").unwrap();
            l.shapes.push(Shape::Path(Path::rect(0.0, 0.0, 100.0, 100.0)));
            l.width = 321.0;
        }
        Ok(())
    })
    .unwrap();

    let r = run(&mut s, "file.revertGlyph", json!({"glyphs": ["A"]}));
    assert_eq!(r["reverted"], json!(["A"]));
    assert_eq!(layer(&s, "A", "m01"), saved_a, "A is as it was saved");
    assert_eq!(layer(&s, "B", "m01").width, 321.0, "B keeps its unsaved edit");
    assert!(s.doc().unwrap().modified());

    run(&mut s, "edit.undo", json!({}));
    assert_eq!(layer(&s, "A", "m01").width, 321.0, "the revert is one undo step");

    // With `layers`, only those layers come back; a layer added since the save is removed.
    add_backup(&mut s, "B", vec![]);
    run(&mut s, "file.revertGlyph", json!({"glyphs": ["B"], "layers": ["bk"]}));
    let b = s.font().unwrap().glyph("B").unwrap().clone();
    assert_eq!(b.layers.len(), 1, "the backup layer added since the save is gone");
    assert_eq!(b.layers[0].width, 321.0, "the master layer was not named, so it keeps its edit");

    // Without `glyphs`: every glyph that differs from the saved file.
    let r = run(&mut s, "file.revertGlyph", json!({}));
    assert_eq!(r["reverted"], json!(["A", "B"]));
    assert_eq!(layer(&s, "B", "m01").width, 600.0);

    // A glyph the saved file does not have is refused, and nothing changes.
    run(&mut s, "glyph.newGlyph", json!({"name": "A.alt"}));
    let before = snapshot(&s);
    assert!(s.execute("file.revertGlyph", &json!({"glyphs": ["A.alt"]})).is_err());
    assert_eq!(snapshot(&s), before);
}

/// Deleted glyphs come back to their neighbours of the saved file, in whatever order they are named, and whatever was deleted
/// or added in front of them since.
#[test]
fn deleted_glyphs_go_back_between_their_saved_neighbours() {
    let order = |s: &Session| s.font().unwrap().glyphs.iter().map(|g| g.name.clone()).collect::<Vec<String>>();
    let mut s = Session::with_document();
    let saved = order(&s);
    s.edit("delete", |font| {
        for name in [".notdef", "B", "C", "E"] {
            font.remove_glyph(name)?;
        }
        Ok(())
    })
    .unwrap();
    let deleted = order(&s);

    run(&mut s, "file.revertGlyph", json!({"glyphs": ["E"]}));
    let without: Vec<String> = saved.iter().filter(|n| ![".notdef", "B", "C"].contains(&n.as_str())).cloned().collect();
    assert_eq!(order(&s), without, "alone, behind D");
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(order(&s), deleted);

    run(&mut s, "file.revertGlyph", json!({"glyphs": ["E", "C", ".notdef", "B"]}));
    assert_eq!(order(&s), saved);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(order(&s), deleted, "one undo step");
}

/// Some points alone go back, from another layer or from the saved file, as long as the shape has the same points there.
#[test]
fn chosen_points_go_back_and_the_others_stay() {
    let mut s = Session::with_document();
    let square = |right: f64| vec![Shape::Path(Path::rect(0.0, 0.0, right, 100.0))];
    add_backup(&mut s, "A", square(50.0));
    s.edit("draw", |font| {
        font.glyph_mut("A")?.layer_mut("m01").unwrap().shapes = square(100.0);
        Ok(())
    })
    .unwrap();
    let was = xs(&layer(&s, "A", "bk").shapes[0]);
    let now = xs(&layer(&s, "A", "m01").shapes[0]);
    let at = now.iter().position(|x| *x == 100.0).unwrap();
    let mut mixed = now.clone();
    mixed[at] = was[at];
    run(&mut s, "edit.copyLayerToLayer", json!({"glyphs": ["A"], "from": "bk", "to": "m01", "points": [[0, at]]}));
    assert_eq!(xs(&layer(&s, "A", "m01").shapes[0]), mixed);

    let before = snapshot(&s);
    let refused = [
        ("edit.copyLayerToLayer", json!({"glyphs": ["A"], "from": "bk", "to": "m01", "points": [[0, 9]]})),
        ("edit.copyLayerToLayer", json!({"glyphs": ["A"], "from": "bk", "to": "m01", "points": [[0, 0]], "mode": "append"})),
        ("file.revertGlyph", json!({"glyphs": ["A"], "layers": ["m01"], "points": [[0, at]]})),
        ("file.revertGlyph", json!({"glyphs": ["A"], "points": [[0, at]]})),
    ];
    for (id, params) in refused {
        assert!(s.execute(id, &params).is_err(), "{id} {params}: the saved layer has no shape, a point is not there, or the layer is not named");
    }
    assert_eq!(snapshot(&s), before);
}

#[test]
fn copy_layer_to_layer_replaces_or_appends() {
    let mut s = Session::with_document();
    s.edit("draw", |font| {
        let mut g = font.glyph_mut("A")?;
        let l = g.layer_mut("m01").unwrap();
        l.shapes.push(Shape::Path(Path::rect(0.0, 0.0, 100.0, 100.0)));
        l.shapes.push(Shape::Component(Component::new("B", 200.0, 0.0)));
        Ok(())
    })
    .unwrap();
    add_backup(&mut s, "A", vec![Shape::Path(Path::rect(0.0, 0.0, 50.0, 50.0))]);

    let r = run(&mut s, "edit.copyLayerToLayer", json!({"glyphs": ["A", "B"], "from": "m01", "to": "bk"}));
    assert_eq!(r["copied"], json!(["A"]));
    assert_eq!(r["skipped"][0]["glyph"], "B", "B has no layer bk");
    assert_eq!(layer(&s, "A", "bk").shapes, layer(&s, "A", "m01").shapes, "replace drops what bk had");
    assert_eq!(layer(&s, "A", "bk").width, 600.0, "the width is not copied");

    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "edit.copyLayerToLayer", json!({"glyphs": ["A"], "from": "m01", "to": "bk", "mode": "append"}));
    let bk = layer(&s, "A", "bk");
    assert_eq!(bk.shapes.len(), 3, "append keeps the old square and adds the path and the component");
    assert_eq!(xs(&bk.shapes[0]).iter().cloned().fold(0.0, f64::max), 50.0);
    assert!(matches!(&bk.shapes[2], Shape::Component(c) if c.glyph == "B"));

    let before = snapshot(&s);
    assert!(s.execute("edit.copyLayerToLayer", &json!({"glyphs": ["B"], "from": "m01", "to": "bk"})).is_err(), "no glyph has both layers");
    assert!(s.execute("edit.copyLayerToLayer", &json!({"from": "m01", "to": "bk", "mode": "merge"})).is_err());
    assert_eq!(snapshot(&s), before);
}

/// A layer in which nothing is drawn takes the width with the drawing. One with a drawing keeps its own, and the reply and
/// the message name its glyph, also when the copy is a step of a batch.
#[test]
fn copy_layer_to_layer_brings_the_width_where_nothing_is_drawn() {
    let mut s = Session::with_document();
    let square = || vec![Shape::Path(Path::rect(0.0, 0.0, 100.0, 100.0))];
    s.edit("draw", |font| {
        // Nothing is drawn in E, so there is no drawing for its width to come with.
        font.glyph_mut("E")?.layer_mut("m01").unwrap().width = 250.0;
        for (name, width) in [("A", 321.0), ("B", 432.0), ("C", 543.0), ("D", 600.0)] {
            let mut g = font.glyph_mut(name)?;
            let l = g.layer_mut("m01").unwrap();
            (l.shapes, l.width) = (square(), width);
        }
        Ok(())
    })
    .unwrap();
    // The layer bk is 600 wide. That of C has only an image to draw over, that of D is as wide as the drawing.
    let image = Image { path: Some("sketch.png".into()), ..Image::default() };
    for (name, shapes) in [("A", vec![]), ("B", square()), ("C", vec![Shape::Image(Box::new(image))]), ("D", square()), ("E", vec![])] {
        add_backup(&mut s, name, shapes);
    }
    let widths = |s: &Session| ["A", "B", "C", "D", "E"].map(|name| layer(s, name, "bk").width);

    let copy = json!({"glyphs": ["A", "B", "C", "D", "E"], "from": "m01", "to": "bk"});
    let reply = run(&mut s, "edit.copyLayerToLayer", copy.clone());
    assert_eq!(widths(&s), [321.0, 600.0, 543.0, 600.0, 600.0]);
    assert_eq!(reply["widthKept"], json!(["B"]));
    let said = run(&mut s, "commands.describeResult", json!({"command": "edit.copyLayerToLayer", "params": copy, "reply": reply}));
    assert_eq!(said["notice"]["text"], "Width left as it was: B");

    run(&mut s, "edit.undo", json!({}));
    assert_eq!(widths(&s), [600.0; 5], "the drawing and the width are one step");
    let steps = json!({"steps": [{"command": "edit.copyLayerToLayer", "params": copy}]});
    let reply = run(&mut s, "command.batch", steps.clone());
    let said = run(&mut s, "commands.describeResult", json!({"command": "command.batch", "params": steps, "reply": reply}));
    assert_eq!(said["notice"]["text"], "Width left as it was: B");
}

#[test]
fn paste_after_widens_the_advance() {
    let mut s = Session::with_document();
    s.edit("draw", |font| {
        for (name, width, rect) in [("A", 200.0, (0.0, 100.0)), ("B", 300.0, (10.0, 50.0)), ("T", 100.0, (0.0, 0.0))] {
            let mut g = font.glyph_mut(name)?;
            let l = g.layer_mut("m01").unwrap();
            l.width = width;
            if rect.1 > 0.0 {
                l.shapes.push(Shape::Path(Path::rect(rect.0, 0.0, rect.1, 100.0)));
            }
        }
        Ok(())
    })
    .unwrap();
    let copied = run(&mut s, "edit.copy", json!({"glyphs": ["A", "B"]}));

    let r = run(&mut s, "edit.pasteAfter", json!({"glyph": "T", "json": copied["json"]}));
    assert_eq!(r["pasted"], json!(["A", "B"]));
    let t = layer(&s, "T", "m01");
    assert_eq!(t.width, 600.0, "100 plus the widths of A and B");
    assert_eq!(r["width"], 600.0);
    assert_eq!(t.shapes.len(), 2);
    let range = |sh: &Shape| {
        let x = xs(sh);
        (x.iter().cloned().fold(f64::MAX, f64::min), x.iter().cloned().fold(f64::MIN, f64::max))
    };
    assert_eq!(range(&t.shapes[0]), (100.0, 200.0), "A starts at T's old advance");
    assert_eq!(range(&t.shapes[1]), (310.0, 350.0), "B starts after A's advance");
    assert_eq!(r["selection"]["shapes"], json!([0, 1]));

    // Pasting again goes after what is there now: the word grows.
    run(&mut s, "edit.pasteAfter", json!({"glyph": "T", "json": copied["json"]}));
    assert_eq!(layer(&s, "T", "m01").width, 1100.0);

    // A copied glyph holding a component of the target is refused, and nothing changes.
    s.edit("component", |font| {
        font.glyph_mut("C")?.layer_mut("m01").unwrap().shapes.push(Shape::Component(Component::new("T", 0.0, 0.0)));
        Ok(())
    })
    .unwrap();
    let with_t = run(&mut s, "edit.copy", json!({"glyphs": ["C"]}));
    let before = snapshot(&s);
    assert!(s.execute("edit.pasteAfter", &json!({"glyph": "T", "json": with_t["json"]})).is_err());
    let fragment = run(&mut s, "edit.copy", json!({"glyph": "A"}));
    assert!(s.execute("edit.pasteAfter", &json!({"glyph": "T", "json": fragment["json"]})).is_err(), "a drawing fragment is refused");
    assert_eq!(snapshot(&s), before);
}

#[test]
fn compare_layers_with_tolerance() {
    let mut s = Session::with_document();
    let square = Path::rect(0.0, 0.0, 100.0, 100.0);
    let mut moved = square.clone();
    moved.nodes[1].x += 0.5;
    s.edit("draw", |font| {
        for name in ["A", "B"] {
            font.glyph_mut(name)?.layer_mut("m01").unwrap().shapes.push(Shape::Path(square.clone()));
        }
        Ok(())
    })
    .unwrap();
    add_backup(&mut s, "A", vec![Shape::Path(moved)]);
    add_backup(&mut s, "B", vec![Shape::Path(square.clone())]);

    let r = run(&mut s, "font.compareLayers", json!({"glyphs": ["A", "B", "C"], "layerA": "m01", "layerB": "bk"}));
    assert_eq!(r["different"], json!(["A"]));
    assert_eq!(r["first"], "A");
    assert_eq!(r["same"], 1);
    assert_eq!(r["missing"], json!(["C"]));
    assert!(r["details"][0]["reason"].as_str().unwrap().contains("node 1 of path 0"));

    let r = run(&mut s, "font.compareLayers", json!({"glyphs": ["A", "B"], "layerA": "m01", "layerB": "bk", "tolerance": 1}));
    assert_eq!(r["different"], json!([]));
    assert_eq!(r["same"], 2);

    assert!(s.execute("font.compareLayers", &json!({"layerA": "m01", "layerB": "nope"})).is_err(), "no glyph has both layers");
    assert!(s.execute("font.compareLayers", &json!({"layerA": "m01", "layerB": "bk", "tolerance": -1})).is_err());
}

/// A master added since the save keeps its layers: the saved glyph has none for it.
#[test]
fn revert_glyph_keeps_the_layers_of_a_master_added_since_the_save() {
    let mut s = Session::with_document();
    let saved = layer(&s, "A", "m01");
    let id = run(&mut s, "font.master.add", json!({}))["master"]["id"].as_str().unwrap().to_string();
    s.edit("change", |font| {
        for l in &mut font.glyph_mut("A")?.layers {
            l.width = 321.0;
        }
        font.glyphs.retain(|g| g.name != "B");
        Ok(())
    })
    .unwrap();

    let r = run(&mut s, "file.revertGlyph", json!({}));
    assert_eq!(r["reverted"], json!(["A"]), "{r}");
    assert_eq!(layer(&s, "A", "m01"), saved);
    assert_eq!(layer(&s, "A", &id).width, 321.0, "the new master's layer stays");
    run(&mut s, "file.revertGlyph", json!({"glyphs": ["B"]}));
    assert!(layer(&s, "B", &id).shapes.is_empty(), "a glyph put back has a layer for the new master");
    assert!(s.execute("file.revertGlyph", &json!({"glyphs": ["A"], "layers": [id]})).is_err(), "a master's layer is not removed");
}

/// The saved glyph's layers of a master deleted since have no place in the font.
#[test]
fn revert_glyph_leaves_out_the_layers_of_a_master_deleted_since_the_save() {
    let mut s = Session::with_document();
    let id = run(&mut s, "font.master.add", json!({}))["master"]["id"].as_str().unwrap().to_string();
    let dir = std::env::temp_dir().join(format!("glyphcraft-revert-master-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    run(&mut s, "file.saveAs", json!({"path": dir.join("Two.glyphcraft")}));
    s.edit("change", |font| {
        std::sync::Arc::make_mut(&mut font.masters).retain(|m| m.id != id);
        for i in 0..font.glyphs.len() {
            if let Some(mut g) = font.glyphs.get_mut_at(i) {
                g.layers.retain(|l| l.master != id);
            }
        }
        font.glyph_mut("A")?.layer_mut("m01").unwrap().width = 321.0;
        Ok(())
    })
    .unwrap();
    let r = run(&mut s, "file.revertGlyph", json!({"glyphs": ["A", "B"]}));
    assert_eq!((&r["reverted"], &r["unchanged"]), (&json!(["A"]), &json!(["B"])), "{r}");
    assert_ne!(layer(&s, "A", "m01").width, 321.0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn copying_the_whole_drawing_brings_its_width_and_anchors() {
    let mut s = Session::with_document();
    add_backup(&mut s, "A", vec![Shape::Path(Path::rect(0.0, 0.0, 50.0, 100.0))]);
    s.edit("draw", |font| {
        let mut g = font.glyph_mut("A")?;
        let main = g.layer_mut("m01").unwrap();
        main.shapes = vec![Shape::Path(Path::rect(0.0, 0.0, 100.0, 100.0))];
        main.anchors = vec![Anchor::new("top", 50.0, 100.0)];
        let backup = g.layers.iter_mut().find(|l| l.id == "bk").unwrap();
        backup.width = 321.0;
        backup.anchors = vec![Anchor::new("top", 25.0, 100.0)];
        backup.info.hints = vec![CornerHint::new("_corner.serif", 0, 0).to_hint()];
        Ok(())
    })
    .unwrap();
    run(&mut s, "edit.copyLayerToLayer", json!({"glyphs": ["A"], "from": "bk", "to": "m01", "whole": true}));
    let main = layer(&s, "A", "m01");
    assert_eq!(main.width, 321.0);
    assert_eq!(main.anchors, vec![Anchor::new("top", 25.0, 100.0)]);
    assert_eq!(main.info.hints, layer(&s, "A", "bk").info.hints);
    assert_eq!(main.info.hints.len(), 1);
}
