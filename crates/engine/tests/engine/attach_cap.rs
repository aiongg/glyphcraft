//! Cap component commands (M13.40): `capComponent.add` on two neighbouring nodes, `decompose`,
//! `setFit`, `setGlyph`, `setScale` and `setAlignment`, their refusals, and the hint's `.glyphs`
//! round trip. The fitting itself is tested in `glyphcraft_model::attach`.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_geom::Vec2;
use glyphcraft_model::attach::{CapHint, cap_hint};
use glyphcraft_model::corner::CornerAlignment;
use glyphcraft_model::{Anchor, Font, Node, NodeKind, Path, Shape};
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

/// `_cap.flag` and `_cap.wide` (origin caps), `_cap_flag` and `flag` (not cap glyphs), `l` (an
/// 80-unit stem and an open path) and `i` (a stem end of zero length).
fn session() -> Session {
    let mut font = Font::new("Caps");
    let flag = lines(false, &[(0.0, 20.0), (-40.0, -30.0), (100.0, -30.0), (100.0, 20.0)]);
    let glyphs: [(&str, Vec<Shape>, f64); 6] = [
        ("_cap.flag", vec![flag.clone()], 100.0),
        ("_cap.wide", vec![flag.clone()], 200.0),
        ("_cap_flag", vec![flag.clone()], 100.0),
        ("flag", vec![flag], 100.0),
        (
            "l",
            vec![
                lines(true, &[(100.0, 0.0), (180.0, 0.0), (180.0, 700.0), (100.0, 700.0)]),
                lines(false, &[(300.0, 0.0), (300.0, 100.0), (400.0, 100.0)]),
            ],
            280.0,
        ),
        ("i", vec![lines(true, &[(100.0, 0.0), (100.0, 0.0), (100.0, 500.0), (0.0, 500.0)])], 280.0),
    ];
    for (name, shapes, width) in glyphs {
        if font.glyph(name).is_none() {
            font.add_glyph(name, Vec::new(), width).unwrap();
        }
        let mut g = font.glyph_mut(name).unwrap();
        let l = g.layer_mut("m01").unwrap();
        l.shapes = shapes;
        l.width = width;
        if name.contains("flag") || name.contains("wide") {
            l.anchors.push(Anchor::new("origin", 0.0, 0.0));
        }
    }
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    s
}

fn caps(s: &Session, glyph: &str) -> Vec<CapHint> {
    let layer = s.font().unwrap().glyph(glyph).unwrap().layer("m01").unwrap();
    layer.info.hints.iter().map(|h| cap_hint(h).unwrap().unwrap()).collect()
}

fn add(s: &mut Session, points: Value) -> Value {
    run(s, "capComponent.add", json!({"glyph": "l", "points": points, "cap": "_cap.flag"}))
}

#[test]
fn cap_component_add_sits_on_the_first_node_in_path_order() {
    let mut s = session();
    let r = add(&mut s, json!([[0, 3], [0, 2]]));
    assert_eq!((r["caps"].clone(), r["replaced"].clone()), (json!([0]), json!(false)));
    assert_eq!(r["selection"], json!({"glyph": "l", "layer": "m01", "caps": [0]}));
    assert!(r.get("warning").is_none(), "{r}");
    // Model node 2 of a closed path is the file's node 1.
    assert_eq!(caps(&s, "l"), [CapHint::fitted("_cap.flag", 0, 1)]);
    // The cap is drawn 100 wide and the stem is 80: it is fitted, and both sides stay upright.
    let outline = s.font().unwrap().outline("l", "m01").unwrap();
    let ends: Vec<(f64, f64)> = outline.elements().iter().filter_map(|e| e.end_point()).map(|p| (p.x, p.y)).collect();
    assert!(ends.contains(&(180.0, 680.0)) && ends.contains(&(100.0, 680.0)), "{ends:?}");
    // The same pair in the other order replaces it; the closing segment's first node is the last.
    let r = add(&mut s, json!([[0, 2], [0, 3]]));
    assert_eq!(r["replaced"], json!(true));
    add(&mut s, json!([[0, 0], [0, 3]]));
    assert_eq!(caps(&s, "l"), [CapHint::fitted("_cap.flag", 0, 1), CapHint::fitted("_cap.flag", 0, 2)]);
    // The outline has both caps fitted.
    let outline = s.font().unwrap().outline("l", "m01").unwrap();
    let ys: Vec<f64> = outline.elements().iter().filter_map(|e| e.end_point()).map(|p| p.y).collect();
    assert!(ys.contains(&730.0), "the top cap is drawn: {ys:?}");
}

#[test]
fn cap_component_settings_write_the_stored_keys() {
    let mut s = session();
    add(&mut s, json!([[0, 2], [0, 3]]));
    for fit in [false, true] {
        run(&mut s, "capComponent.setFit", json!({"glyph": "l", "caps": [0], "fit": fit}));
        assert_eq!(caps(&s, "l")[0].fit, fit);
    }
    run(&mut s, "capComponent.setAlignment", json!({"glyph": "l", "caps": [0], "mode": "right"}));
    run(&mut s, "capComponent.setScale", json!({"glyph": "l", "caps": [0], "scaleY": 50}));
    let r = run(&mut s, "capComponent.setGlyph", json!({"glyph": "l", "caps": [0], "cap": "_cap.wide"}));
    assert!(r.get("warning").is_none(), "{r}");
    let want = CapHint { scale: Vec2::new(1.0, 0.5), alignment: CornerAlignment::Right, fit: true, ..CapHint::new("_cap.wide", 0, 1) };
    assert_eq!(caps(&s, "l"), [want]);
    let hint = &s.font().unwrap().glyph("l").unwrap().layer("m01").unwrap().info.hints[0];
    assert_eq!(hint.value.as_dict().unwrap().get("options").and_then(|v| v.as_num()).map(|n| n.as_f64()), Some(9.0), "right (1) plus Fit (8)");
    // Alignment keeps Fit; Fit keeps the alignment.
    run(&mut s, "capComponent.setFit", json!({"glyph": "l", "caps": [0], "fit": false}));
    assert_eq!(caps(&s, "l")[0].alignment, CornerAlignment::Right);
    // Hostile values are refused with nothing changed.
    let e = run_err(&mut s, "capComponent.setScale", json!({"glyph": "l", "caps": [0], "scaleX": 1e9}));
    assert!(e.contains("10000 percent"), "{e}");
    run_err(&mut s, "capComponent.setScale", json!({"glyph": "l", "caps": [0], "scaleX": 0}));
    run_err(&mut s, "capComponent.setFit", json!({"glyph": "l", "caps": [0], "fit": "yes"}));
    run_err(&mut s, "capComponent.setAlignment", json!({"glyph": "l", "caps": [0], "mode": "up"}));
    run_err(&mut s, "capComponent.setGlyph", json!({"glyph": "l", "caps": [0], "cap": "flag"}));
    let e = run_err(&mut s, "capComponent.setFit", json!({"glyph": "l", "caps": [5], "fit": true}));
    assert!(e.contains("does not resolve"), "{e}");
}

#[test]
fn decompose_cap_writes_the_drawn_outline_and_undoes() {
    let mut s = session();
    add(&mut s, json!([[0, 2], [0, 3]]));
    add(&mut s, json!([[0, 0], [0, 1]]));
    let drawn = s.font().unwrap().outline("l", "m01").unwrap();
    let before = s.font().unwrap().glyph("l").unwrap().clone();
    let r = run(&mut s, "capComponent.decompose", json!({"glyph": "l", "caps": [0]}));
    assert_eq!(r["decomposed"], json!(1));
    assert_eq!(caps(&s, "l").len(), 1, "the other cap stays");
    assert_eq!(s.font().unwrap().outline("l", "m01").unwrap(), drawn, "the moved cap still sits on its nodes");
    run(&mut s, "capComponent.decompose", json!({"glyph": "l"}));
    assert!(caps(&s, "l").is_empty());
    assert_eq!(s.font().unwrap().outline("l", "m01").unwrap(), drawn);
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(s.font().unwrap().glyph("l").unwrap(), &before, "undo gives back the glyph");
    let e = run_err(&mut s, "capComponent.decompose", json!({"glyph": "i"}));
    assert!(e.contains("no cap components"), "{e}");
}

#[test]
fn a_zero_length_stem_end_warns_and_refuses_to_decompose() {
    let mut s = session();
    let r = run(&mut s, "capComponent.add", json!({"glyph": "i", "points": [[0, 0], [0, 1]], "cap": "_cap.flag"}));
    assert!(r["warning"].as_str().is_some_and(|w| w.contains("zero length")), "{r}");
    let e = run_err(&mut s, "capComponent.decompose", json!({"glyph": "i"}));
    assert!(e.contains("zero length"), "{e}");
}

#[test]
fn the_cap_hint_round_trips_through_a_glyphs_file() {
    let mut s = session();
    add(&mut s, json!([[0, 2], [0, 3]]));
    run(&mut s, "capComponent.setAlignment", json!({"glyph": "l", "caps": [0], "mode": "right"}));
    run(&mut s, "capComponent.setScale", json!({"glyph": "l", "caps": [0], "scaleX": 150, "scaleY": 75}));
    let font = s.font().unwrap();
    let text = glyphcraft_io_glyphs::write(font).unwrap();
    assert!(text.contains("type = Cap;"), "{text}");
    let back = glyphcraft_io_glyphs::read(&text).unwrap();
    let hints = |f: &Font| f.glyph("l").unwrap().layer("m01").unwrap().info.hints.clone();
    assert_eq!(hints(&back), hints(font));
    assert_eq!(glyphcraft_io_glyphs::write(&back).unwrap(), text);
}

/// A copied cap keeps its glyph, scale, alignment and Fit, and goes onto the straight segment whose
/// two nodes are selected; one node, or two nodes of no segment, are refused with nothing changed
/// (`cap.copyPasteOntoSegments`).
#[test]
fn a_copied_cap_pastes_onto_the_two_nodes_of_a_segment() {
    let mut s = session();
    add(&mut s, json!([[0, 3], [0, 2]]));
    run(&mut s, "capComponent.setFit", json!({"glyph": "l", "caps": [0], "fit": false}));
    run(&mut s, "capComponent.setAlignment", json!({"glyph": "l", "caps": [0], "mode": "right"}));
    let text = run(&mut s, "edit.copy", json!({"glyph": "l", "caps": [0]}))["json"].as_str().unwrap().to_string();
    // The bottom segment runs from model node 0, which the file numbers 3, to model node 1.
    let r = run(&mut s, "edit.paste", json!({"glyph": "l", "json": text, "points": [[0, 0], [0, 1]]}));
    assert_eq!((r["caps"].clone(), r["flavour"].clone()), (json!([1]), json!("caps")));
    let caps = caps(&s, "l");
    assert_eq!(caps.len(), 2);
    assert_eq!((caps[1].shape, caps[1].node), (0, 3));
    assert_eq!((caps[1].fit, caps[1].alignment, caps[1].scale), (caps[0].fit, caps[0].alignment, caps[0].scale));
    assert!(!caps[1].fit && caps[1].alignment == CornerAlignment::Right);
    let e = run_err(&mut s, "edit.paste", json!({"glyph": "l", "json": text, "points": [[0, 0]]}));
    assert!(e.contains("no segment to paste"), "{e}");
    let e = run_err(&mut s, "edit.paste", json!({"glyph": "l", "json": text, "points": [[0, 0], [1, 0]]}));
    assert!(e.contains("no segment to paste"), "{e}");
    let e = run_err(&mut s, "edit.copy", json!({"glyph": "l", "caps": [0], "brushes": [0]}));
    assert!(e.contains("one kind at a time"), "{e}");
}

/// The hint upkeep moves a cap with its first node: a node inserted before the capped segment keeps
/// the cap on that segment, and deleting the cap's node removes the cap and reports it, as it does
/// a corner component.
#[test]
fn a_cap_follows_its_nodes_through_node_edits() {
    let mut s = session();
    add(&mut s, json!([[0, 3], [0, 2]]));
    // A node in the right side (the segment ending at model node 2) comes before the top segment.
    let r = run(&mut s, "path.insertNode", json!({"glyph": "l", "segment": [0, 2]}));
    assert!(r.get("hintUpkeep").is_none(), "{r}");
    // The top segment now runs from model node 3, which the file numbers 2, to model node 4.
    assert_eq!(caps(&s, "l"), [CapHint::fitted("_cap.flag", 0, 2)]);
    let outline = s.font().unwrap().outline("l", "m01").unwrap();
    let ys: Vec<f64> = outline.elements().iter().filter_map(|e| e.end_point()).map(|p| p.y).collect();
    assert!(ys.contains(&730.0), "the cap is still drawn on the top: {ys:?}");
    let r = run(&mut s, "edit.delete", json!({"glyph": "l", "points": [[0, 3]]}));
    let removed = r["hintUpkeep"]["removed"].to_string();
    assert!(removed.contains("cap component"), "{r}");
    assert!(caps(&s, "l").is_empty());
}

/// How far a cap sits along its stem is kept by our own file, by version 2 and 3 of `.glyphs` and by copy and paste; 0 is not
/// written, and a value out of range or one that puts the cap past the other end is refused.
#[test]
fn a_caps_place_along_the_stem_is_drawn_and_kept_by_every_file() {
    let mut s = session();
    add(&mut s, json!([[0, 2], [0, 3]]));
    let top =
        |s: &Session| s.font().unwrap().outline("l", "m01").unwrap().elements().iter().filter_map(|e| e.end_point()).map(|p| p.y).fold(0.0, f64::max);
    let was = top(&s);
    let r = run(&mut s, "capComponent.setScale", json!({"glyph": "l", "caps": [0], "along": -40}));
    assert!(r.get("warning").is_none(), "{r}");
    assert_eq!((caps(&s, "l")[0].along, top(&s)), (-40.0, was - 40.0));
    for bad in [json!(-900), json!(40000)] {
        run_err(&mut s, "capComponent.setScale", json!({"glyph": "l", "caps": [0], "along": bad}));
    }
    let along = |f: &Font| cap_hint(&f.glyph("l").unwrap().layer("m01").unwrap().info.hints[0]).unwrap().unwrap().along;
    let mut font = s.font().unwrap().clone();
    let native: Font = serde_json::from_str(&serde_json::to_string(&font).unwrap()).unwrap();
    assert_eq!(along(&native), -40.0);
    let third = glyphcraft_io_glyphs::read(&glyphcraft_io_glyphs::write(&font).unwrap()).unwrap();
    assert_eq!(along(&third), -40.0);
    font = third;
    font.source.glyphs_version = Some(2);
    let second = glyphcraft_io_glyphs::read(&glyphcraft_io_glyphs::write(&font).unwrap()).unwrap();
    assert_eq!(along(&second), -40.0);
    let text = run(&mut s, "edit.copy", json!({"glyph": "l", "caps": [0]}))["json"].clone();
    run(&mut s, "edit.paste", json!({"glyph": "l", "json": text, "points": [[0, 0], [0, 1]]}));
    assert_eq!(caps(&s, "l")[1].along, -40.0);
    run(&mut s, "capComponent.setScale", json!({"glyph": "l", "caps": [0], "along": 0}));
    assert_eq!((caps(&s, "l")[0].along, top(&s)), (0.0, was));
}
