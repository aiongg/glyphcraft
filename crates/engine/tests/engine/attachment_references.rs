//! Corner, cap, segment and brush glyphs are references like components (P12.components.1): a
//! rename keeps the glyphs that use them drawn as before, a removal asks what happens to the uses,
//! and the queries list the users.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_hinting::{Edge, NodeRef, PsHint, ps_hints, set_ps_hints};
use glyphcraft_model::attach::{Attachment, CapHint, SegmentHint, cap_hint, insert_attachments, is_attachment, used_glyph};
use glyphcraft_model::corner::{CornerHint, is_corner};
use glyphcraft_model::plist::{Str, Value as Plist};
use glyphcraft_model::{Anchor, Background, Component, Font, Hint, Layer, Node, NodeKind, Path, Shape, rename_glyphs};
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

fn lines(closed: bool, points: &[(f64, f64)]) -> Shape {
    Shape::Path(Path::new(closed, points.iter().map(|&(x, y)| Node::new(x, y, NodeKind::Line)).collect()))
}

fn rect(x0: f64, x1: f64, top: f64) -> Shape {
    lines(true, &[(x0, 0.0), (x1, 0.0), (x1, top), (x0, top)])
}

const ATTACHED: [&str; 4] = ["_corner.one", "_cap.flag", "_segment.wave", "_brush.bar"];

/// `H` holds four rectangles with a corner, a cap, a segment component and a brush, one each, and a
/// stem hint between the right-hand nodes of the first; its background holds a rectangle with a
/// corner. `N` has components of `H` and of the corner glyph.
fn session() -> Session {
    let mut font = Font::new("Attached");
    let ends = vec![Anchor::new("start", 0.0, 0.0), Anchor::new("end", 200.0, 0.0)];
    let glyphs: [(&str, Shape, Vec<Anchor>); 5] = [
        ("_corner.one", lines(false, &[(0.0, 50.0), (-50.0, 50.0), (-50.0, 0.0), (25.0, 0.0)]), vec![]),
        ("_corner.two", lines(false, &[(0.0, 30.0), (-30.0, 30.0), (-30.0, 0.0), (15.0, 0.0)]), vec![]),
        ("_cap.flag", lines(false, &[(0.0, 20.0), (-40.0, -30.0), (100.0, -30.0), (100.0, 20.0)]), vec![Anchor::new("origin", 0.0, 0.0)]),
        ("_segment.wave", lines(false, &[(0.0, 0.0), (100.0, 30.0), (200.0, 0.0)]), ends.clone()),
        ("_brush.bar", lines(true, &[(0.0, -10.0), (200.0, -10.0), (200.0, 10.0), (0.0, 10.0)]), ends),
    ];
    for (name, shape, anchors) in glyphs {
        font.add_glyph(name, Vec::new(), 200.0).unwrap();
        let mut g = font.glyph_mut(name).unwrap();
        let l = g.layer_mut("m01").unwrap();
        l.shapes = vec![shape];
        l.anchors = anchors;
    }
    {
        let mut g = font.glyph_mut("H").unwrap();
        let l = g.layer_mut("m01").unwrap();
        l.shapes = vec![rect(0.0, 300.0, 500.0), rect(400.0, 480.0, 700.0), rect(600.0, 1000.0, 400.0), rect(1200.0, 1600.0, 300.0)];
        let node = |n| Edge::Node(NodeRef::new(0, n));
        set_ps_hints(l, &[PsHint::stem(true, node(1), node(2))]).unwrap();
        l.info.hints.extend([
            CornerHint::new("_corner.one", 0, 3).to_hint(),
            CapHint { fit: true, ..CapHint::new("_cap.flag", 1, 1) }.to_hint(),
            Attachment::Segment(SegmentHint::new("_segment.wave", 2, 1)).to_hint(),
            Attachment::Brush(SegmentHint::new("_brush.bar", 3, 1)).to_hint(),
        ]);
        l.info.background = Some(Background {
            shapes: vec![rect(0.0, 200.0, 200.0)],
            hints: vec![CornerHint::new("_corner.one", 0, 3).to_hint()],
            ..Default::default()
        });
    }
    font.glyph_mut("N").unwrap().layer_mut("m01").unwrap().shapes =
        vec![Shape::Component(Component::new("H", 0.0, 0.0)), Shape::Component(Component::new("_corner.one", 0.0, 0.0))];
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    s
}

fn layer(s: &Session, glyph: &str) -> Layer {
    s.font().unwrap().glyph(glyph).unwrap().layer("m01").unwrap().clone()
}

/// The shapes of `glyph` with its attachments fitted, as the editor and the export draw them.
fn drawn(s: &Session, glyph: &str) -> Vec<Shape> {
    let l = layer(s, glyph);
    insert_attachments(s.font().unwrap(), &l).unwrap().unwrap_or(l.shapes)
}

fn attached_names(hints: &[Hint]) -> Vec<&str> {
    hints.iter().filter_map(used_glyph).map(|(_, name)| name).collect()
}

/// The places of the nodes that the stem hint of `H` links.
fn stem_nodes(s: &Session) -> Vec<(f64, f64)> {
    let l = layer(s, "H");
    let (_, hint) = ps_hints(&l).unwrap().remove(0);
    [Some(hint.origin), hint.other]
        .into_iter()
        .flatten()
        .map(|e| match e {
            Edge::Node(r) => r.check(&l).map(|n| (n.x, n.y)).unwrap(),
            Edge::Value(v) => panic!("the stem lost its node at {v}"),
        })
        .collect()
}

#[test]
fn a_rename_keeps_the_fitted_outline_and_every_other_key_of_the_hint() {
    let mut s = session();
    s.edit("a key of another program", |f| {
        let mut g = f.glyph_mut("H")?;
        for h in &mut g.layer_mut("m01").unwrap().info.hints {
            if let Plist::Dict(d) = &mut h.value {
                d.insert("zNote", Plist::String(Str::new("keep me")));
            }
        }
        Ok(())
    })
    .unwrap();
    let (outline, before) = (drawn(&s, "H"), layer(&s, "H").info.hints.clone());
    assert_ne!(outline, layer(&s, "H").shapes, "the attachments draw something");
    let start = s.doc().unwrap().font.clone();
    for (i, old) in ATTACHED.iter().enumerate() {
        let new = format!("{old}New");
        let kind = old.trim_start_matches('_').split('.').next().unwrap();
        let r = run(&mut s, "glyph.rename", json!({"glyph": old, "newName": new}));
        let place = format!("{kind} component in `H`, layer `m01`");
        assert!(r["updated"].as_array().unwrap().contains(&json!({"name": old, "place": place})), "{r}");
        assert_eq!(r["stillUsed"], json!([]), "{r}");
        assert_eq!(drawn(&s, "H"), outline, "{old}");
        // The attachments follow the stem hint, which comes first.
        let after = layer(&s, "H").info.hints.clone();
        let (was, now) = (before[i + 1].value.as_dict().unwrap(), after[i + 1].value.as_dict().unwrap());
        assert_eq!(now.get("name").and_then(Plist::as_str), Some(new.as_str()));
        let others = |d: &glyphcraft_model::plist::Dict| d.entries.iter().filter(|(k, _)| k.as_str() != "name").cloned().collect::<Vec<_>>();
        assert_eq!(others(now), others(was));
    }
    assert_eq!(attached_names(&layer(&s, "H").info.background.as_ref().unwrap().hints), ["_corner.oneNew"]);
    for _ in ATTACHED {
        run(&mut s, "edit.undo", json!({}));
    }
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &start), "each rename is one undo step");
}

#[test]
fn swapping_two_corner_glyphs_keeps_the_outline() {
    let mut s = session();
    let outline = drawn(&s, "H");
    s.edit("swap", |f| {
        let report = rename_glyphs(f, &[("_corner.one".into(), "_corner.two".into()), ("_corner.two".into(), "_corner.one".into())])?;
        assert!(report.still_used.is_empty(), "{:?}", report.still_used);
        Ok(())
    })
    .unwrap();
    assert_eq!(attached_names(&layer(&s, "H").info.hints)[0], "_corner.two");
    assert_eq!(drawn(&s, "H"), outline);
}

#[test]
fn removing_attached_glyphs_asks_and_remove_drops_the_hints_only() {
    let mut s = session();
    let start = s.doc().unwrap().font.clone();
    let shapes = layer(&s, "H").shapes;
    let e = run_err(&mut s, "glyph.removeGlyph", json!({"glyphs": ["_cap.flag"]}));
    assert!(e.contains("`components`") && e.contains("`H`") && e.contains("corner, cap"), "{e}");
    let r = run(&mut s, "glyph.removeGlyph", json!({"glyphs": ATTACHED, "confirm": false}));
    assert_eq!(r["needs"], json!(["components"]));
    assert_eq!(r["usedAsComponent"], json!([{"glyph": "N", "layer": "m01", "component": "_corner.one"}]));
    let uses: Vec<Value> = ["corner", "cap", "segment", "brush"]
        .iter()
        .zip(ATTACHED)
        .map(|(kind, name)| json!({"glyph": "H", "layer": "m01", "kind": kind, "name": name}))
        .collect();
    assert_eq!(r["usedAsAttachment"], json!(uses), "the background's corner is not listed a second time");

    let r = run(&mut s, "glyph.removeGlyph", json!({"glyphs": ATTACHED, "components": "remove"}));
    assert_eq!(r["usedAsAttachment"], json!(uses));
    let h = layer(&s, "H");
    assert!(attached_names(&h.info.hints).is_empty() && attached_names(&h.info.background.as_ref().unwrap().hints).is_empty());
    assert_eq!(h.shapes, shapes);
    assert_eq!(stem_nodes(&s), [(300.0, 0.0), (300.0, 500.0)]);
    run(&mut s, "edit.undo", json!({}));
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &start), "one undo step");
    // A corner glyph nobody uses needs no answer.
    let r = run(&mut s, "glyph.removeGlyph", json!({"glyphs": ["_corner.two"]}));
    assert_eq!((r["usedAsAttachment"].clone(), r["needs"].clone()), (json!([]), json!([])));
}

#[test]
fn decompose_on_removal_draws_the_attachments_into_the_paths() {
    let mut s = session();
    let start = s.doc().unwrap().font.clone();
    let outline = drawn(&s, "H");
    run(&mut s, "glyph.removeGlyph", json!({"glyphs": ATTACHED, "components": "decompose"}));
    let h = layer(&s, "H");
    assert_eq!(h.shapes, outline);
    assert!(!h.info.hints.iter().any(|h| is_corner(h) || is_attachment(h)));
    // The corner put nodes before the ones the stem links.
    assert_eq!(stem_nodes(&s), [(300.0, 0.0), (300.0, 500.0)]);
    let b = h.info.background.as_ref().unwrap();
    let Shape::Path(p) = &b.shapes[0] else { panic!("not a path") };
    assert!(b.hints.is_empty() && p.nodes.len() == 7, "the background's corner is fitted too: {:?}", p.nodes);
    run(&mut s, "edit.undo", json!({}));
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &start), "one undo step");

    // One kind goes, the others stay attached and the glyph draws as before.
    run(&mut s, "glyph.removeGlyph", json!({"glyphs": ["_corner.one"], "components": "decompose"}));
    assert_eq!(attached_names(&layer(&s, "H").info.hints), ["_cap.flag", "_segment.wave", "_brush.bar"]);
    assert_eq!(drawn(&s, "H"), outline);
}

/// A removed component before the path moves the path's shape index, which attachments store.
#[test]
fn an_attachment_that_stays_follows_its_path_when_a_component_before_it_goes() {
    for (answer, index) in [("remove", 0), ("decompose", 2)] {
        let mut s = session();
        s.edit("mixed", |f| {
            f.glyph_mut("O")?.layer_mut("m01").unwrap().shapes = vec![rect(0.0, 50.0, 60.0), rect(70.0, 90.0, 60.0)];
            let mut g = f.glyph_mut("E")?;
            let l = g.layer_mut("m01").unwrap();
            l.shapes = vec![Shape::Component(Component::new("O", 0.0, 0.0)), rect(400.0, 480.0, 700.0)];
            l.info.hints = vec![CornerHint::new("_corner.one", 1, 3).to_hint(), CapHint { fit: true, ..CapHint::new("_cap.flag", 1, 1) }.to_hint()];
            Ok(())
        })
        .unwrap();
        run(&mut s, "glyph.removeGlyph", json!({"glyphs": ["O", "_corner.one"], "components": answer}));
        let e = layer(&s, "E");
        assert_eq!((e.shapes.len(), e.info.hints.len()), (index + 1, 1), "{answer}");
        let cap = cap_hint(&e.info.hints[0]).unwrap().unwrap();
        assert_eq!(cap.shape, index, "{answer}");
        // The cap still sits on the stem's top: its first node in the file's order is the top right.
        let Shape::Path(p) = &e.shapes[index] else { panic!("not a path") };
        let at = &p.nodes[(cap.node + 1) % p.nodes.len()];
        assert_eq!((at.x, at.y), (480.0, 700.0), "{answer}");
    }
}

#[test]
fn an_attachment_that_cannot_be_fitted_refuses_decompose_and_can_be_removed() {
    let mut s = session();
    s.edit("dangling", |f| {
        f.glyph_mut("E")?.layer_mut("m01").unwrap().info.hints = vec![CornerHint::new("_corner.two", 9, 0).to_hint()];
        Ok(())
    })
    .unwrap();
    let e = run_err(&mut s, "glyph.removeGlyph", json!({"glyphs": ["_corner.two"], "components": "decompose"}));
    assert!(e.contains("`E`") && e.contains("cannot be decomposed"), "{e}");
    run(&mut s, "glyph.removeGlyph", json!({"glyphs": ["_corner.two"], "components": "remove"}));
    assert!(layer(&s, "E").info.hints.is_empty());
}

#[test]
fn the_queries_list_the_users_of_an_attached_glyph() {
    let mut s = session();
    let mut list = |p: Value| run(&mut s, "glyph.listComposites", p)["composites"].clone();
    assert_eq!(list(json!({"glyph": "_corner.one"})), json!(["N"]));
    assert_eq!(list(json!({"glyph": "_corner.one", "attachments": true})), json!(["H", "N"]));
    assert_eq!(list(json!({"glyph": "_cap.flag", "attachments": true})), json!(["H"]));
    assert_eq!(list(json!({"glyph": "_cap.flag", "attachments": true, "recursive": true})), json!(["H", "N"]));
    assert_eq!(list(json!({"glyph": "_cap.flag", "recursive": true})), json!([]));
    let r = run(&mut s, "glyph.listDependencies", json!({"glyph": "_brush.bar", "kind": "components"}));
    assert_eq!((r["components"].clone(), r["attachments"].clone()), (json!([]), json!([{"glyph": "H", "kind": "brush"}])));
    let r = run(&mut s, "glyph.listDependencies", json!({"glyph": "H", "kind": "components"}));
    assert_eq!(r["attachments"], json!([]));
}

/// The Remove Glyphs dialog names the glyphs that use a removed one as an attachment, beside those that use it as a
/// component.
#[test]
fn the_remove_dialog_names_the_users_of_an_attachment() {
    let mut s = session();
    let mut label = |glyph: &str| {
        let d = run(&mut s, "dialog.describe", json!({"dialog": "dialog.removeGlyph", "glyphs": [glyph]}));
        let field = d["fields"].as_array().unwrap().iter().find(|f| f["key"] == "components").unwrap_or_else(|| panic!("{glyph}: {d}")).clone();
        field["label"].as_str().unwrap().to_string()
    };
    assert_eq!(label("_cap.flag"), "Used as a corner, cap, segment component or brush in H");
    assert_eq!(label("_corner.one"), "Used as a component in N, as a corner, cap, segment component or brush in H");
}
