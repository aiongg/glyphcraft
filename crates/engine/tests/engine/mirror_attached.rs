//! Mirroring paths that carry corner and cap components: the drawing with them is mirrored, and the references to the
//! nodes of a path that is reversed for it follow.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_model::attach::{cap_hint, fit_layer};
use glyphcraft_model::corner::{CornerAlignment, CornerHint, corner_hint};
use glyphcraft_model::guide_data::Link;
use glyphcraft_model::{Extra, Font, Image, Layer, Node, NodeKind, Path, Shape, Transform, guide_data};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn lines(closed: bool, points: &[(f64, f64)]) -> Shape {
    Shape::Path(Path::new(closed, points.iter().map(|&(x, y)| Node::new(x, y, NodeKind::Line)).collect()))
}

/// `H`, `I` and `L` hold a stem 200 wide and 700 high; the attachments are not symmetric, but for `_cap.even`.
fn session() -> Session {
    let mut font = Font::new("Mirrored");
    let glyphs = [
        ("_corner.odd", lines(false, &[(0.0, 60.0), (15.0, 20.0), (40.0, 0.0)])),
        ("_cap.odd", lines(false, &[(0.0, 0.0), (-30.0, -20.0), (50.0, -40.0), (200.0, 10.0)])),
        ("_cap.even", lines(false, &[(0.0, 0.0), (100.0, -50.0), (200.0, 0.0)])),
        ("H", lines(true, &STEM)),
        ("I", lines(true, &STEM)),
        ("L", lines(true, &STEM)),
    ];
    for (name, shape) in glyphs {
        if font.glyph(name).is_none() {
            font.add_glyph(name, Vec::new(), 600.0).unwrap();
        }
        font.glyph_mut(name).unwrap().layer_mut("m01").unwrap().shapes = vec![shape];
    }
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    s
}

const STEM: [(f64, f64); 4] = [(0.0, 0.0), (200.0, 0.0), (200.0, 700.0), (0.0, 700.0)];

fn layer<'s>(s: &'s Session, glyph: &str) -> &'s Layer {
    s.font().unwrap().glyph(glyph).unwrap().layer("m01").unwrap()
}

/// The points of the glyph drawn with its attachments, sorted.
fn drawn(s: &Session, glyph: &str) -> Vec<(i64, i64)> {
    let fit = fit_layer(s.font().unwrap(), layer(s, glyph)).unwrap().expect("the layer has attachments");
    assert!(fit.failed.is_empty(), "{glyph}: an attachment was not fitted");
    let nodes = fit.shapes.iter().flat_map(|sh| if let Shape::Path(p) = sh { p.nodes.clone() } else { Vec::new() });
    let mut out: Vec<(i64, i64)> = nodes.map(|n| (n.x.round() as i64, n.y.round() as i64)).collect();
    out.sort_unstable();
    out
}

fn mirrored(points: &[(i64, i64)], horizontal: bool) -> Vec<(i64, i64)> {
    let mut out: Vec<(i64, i64)> = points.iter().map(|&(x, y)| if horizontal { (200 - x, y) } else { (x, 700 - y) }).collect();
    out.sort_unstable();
    out
}

fn corners(s: &Session, glyph: &str) -> Vec<CornerHint> {
    layer(s, glyph).info.hints.iter().filter_map(|h| corner_hint(h).unwrap()).collect()
}

const MIRRORS: [(&str, bool); 2] = [("transform.mirrorHorizontal", true), ("transform.mirrorVertical", false)];

#[test]
fn corners_and_caps_are_mirrored_with_their_path() {
    for (id, horizontal) in MIRRORS {
        for mode in ["left", "right"] {
            let mut s = session();
            run(&mut s, "cornerComponent.add", json!({"glyph": "I", "points": [[0, 0], [0, 1], [0, 2], [0, 3]], "corner": "_corner.odd"}));
            run(&mut s, "cornerComponent.setAlignment", json!({"glyph": "I", "corners": [0, 1, 2, 3], "mode": mode}));
            run(&mut s, "capComponent.add", json!({"glyph": "L", "points": [[0, 2], [0, 3]], "cap": "_cap.odd"}));
            run(&mut s, "capComponent.setAlignment", json!({"glyph": "L", "caps": [0], "mode": mode}));
            let before = (drawn(&s, "I"), drawn(&s, "L"));
            assert_ne!(mirrored(&before.0, horizontal), before.0, "the fixture shows a mirror");
            let out = run(&mut s, id, json!({"glyphs": ["I", "L"]}));
            assert_eq!(out.get("inexact"), None, "{out}");
            assert_eq!((drawn(&s, "I"), drawn(&s, "L")), (mirrored(&before.0, horizontal), mirrored(&before.1, horizontal)), "{id} {mode}");
        }
    }
}

/// Twice gives everything back, at once (the exact inverse of the last transformation) and after another edit.
#[test]
fn mirroring_twice_restores_the_attachments_and_the_references() {
    for at_once in [true, false] {
        let mut s = session();
        run(&mut s, "cornerComponent.add", json!({"glyph": "I", "points": [[0, 1]], "corner": "_corner.odd"}));
        run(&mut s, "hint.ps.addVerticalHint", json!({"glyph": "I", "nodes": [[0, 0], [0, 1]]}));
        let guide = run(&mut s, "guide.addGlobal", json!({"x": 200, "angle": 90}))["guide"].clone();
        run(&mut s, "guide.makePowerGuide", json!({"glyph": "I", "guides": [guide]}));
        let linked = |s: &Session| {
            let links = guide_data::links(&s.font().unwrap().masters[0].guides[0]);
            let mut nodes: Vec<usize> = links.iter().map(|l| l.node).collect();
            nodes.sort_unstable();
            nodes
        };
        let stem = |s: &mut Session| {
            let h = s.query("hint.ps.listHints", &json!({"glyph": "I"})).unwrap()["hints"][0].clone();
            (h["origin"].as_f64().unwrap(), h["size"].as_f64().unwrap(), h["nodes"].clone())
        };
        let before = (layer(&s, "I").shapes.clone(), corners(&s, "I"), linked(&s), stem(&mut s));
        assert_eq!(before.2, [1, 2]);

        run(&mut s, "transform.mirrorHorizontal", json!({"glyph": "I"}));
        let c = &corners(&s, "I")[0];
        assert_eq!((c.scale.x, c.scale.y, c.alignment), (-1.0, 1.0, CornerAlignment::Right));
        // The nodes that were right of the stem are left of it now; the path runs the other way.
        assert_eq!(linked(&s), [2, 3]);
        assert_eq!(stem(&mut s), (200.0, -200.0, json!({"origin": [0, 0], "target": [0, 3]})));

        if !at_once {
            s.edit("other", |f| {
                f.glyph_mut("B")?.layer_mut("m01").unwrap().width += 1.0;
                Ok(())
            })
            .unwrap();
        }
        run(&mut s, "transform.mirrorHorizontal", json!({"glyph": "I"}));
        assert_eq!((layer(&s, "I").shapes.clone(), corners(&s, "I"), linked(&s), stem(&mut s)), before, "at once: {at_once}");
    }
}

#[test]
fn mirroring_the_image_alone_and_back_leaves_the_links() {
    let mut s = session();
    run(&mut s, "cornerComponent.add", json!({"glyph": "I", "points": [[0, 1]], "corner": "_corner.odd"}));
    let guide = run(&mut s, "guide.addGlobal", json!({"x": 200, "angle": 90}))["guide"].clone();
    run(&mut s, "guide.makePowerGuide", json!({"glyph": "I", "guides": [guide]}));
    s.edit("image", |f| {
        let layer = f.glyph_mut("I")?.layer_mut("m01").map(|l| {
            l.info.image = Some(Image { path: None, transform: Transform::default(), crop: None, alpha: None, locked: false, extra: Extra::new() });
        });
        assert!(layer.is_some());
        Ok(())
    })
    .unwrap();
    let links = |s: &Session| guide_data::links(&s.font().unwrap().masters[0].guides[0]).iter().map(|l| l.node).collect::<Vec<_>>();
    let before = (layer(&s, "I").shapes.clone(), links(&s));
    for _ in 0..2 {
        run(&mut s, "transform.mirrorHorizontal", json!({"glyph": "I", "image": true}));
        assert_eq!((layer(&s, "I").shapes.clone(), links(&s)), before);
    }
}

/// The links of a master are read once for all glyphs: 100,000 links read again for each would take minutes.
#[test]
fn mirroring_many_glyphs_moves_the_links_of_each() {
    let mut s = session();
    run(&mut s, "cornerComponent.add", json!({"glyph": "I", "points": [[0, 1]], "corner": "_corner.odd"}));
    run(&mut s, "guide.addGlobal", json!({"x": 200, "angle": 90}));
    let names: Vec<String> = (0..1_000).map(|i| format!("g{i}")).collect();
    let stem = layer(&s, "I").clone();
    s.edit("setup", |font| {
        for name in &names {
            font.add_glyph(name, Vec::new(), 600.0)?;
            *font.glyph_mut(name)?.layer_mut("m01").unwrap() = stem.clone();
        }
        let mut links: Vec<Link> = names.iter().map(|n| Link::global(n, 0, 1)).collect();
        links.extend((links.len()..guide_data::MAX_POWER_LINKS).map(|i| Link::global("H", 0, i)));
        guide_data::set_links(&mut Arc::make_mut(&mut font.masters)[0].guides[0], &links).unwrap();
        Ok(())
    })
    .unwrap();
    let nodes = |s: &Session| {
        let links = guide_data::links(&s.font().unwrap().masters[0].guides[0]);
        assert_eq!(links.len(), guide_data::MAX_POWER_LINKS);
        links.iter().filter(|l| l.glyph.as_deref() != Some("H")).map(|l| l.node).collect::<Vec<_>>()
    };
    run(&mut s, "transform.mirrorHorizontal", json!({"glyphs": names}));
    assert_eq!(nodes(&s), vec![3; names.len()]);
    // The exact inverse puts the layers back by another way.
    run(&mut s, "transform.mirrorHorizontal", json!({"glyphs": names}));
    assert_eq!(nodes(&s), vec![1; names.len()]);
}

/// A cap on a path that is reversed for its corners stays on its stem end; what may not be the mirror image is listed.
#[test]
fn what_is_not_mirrored_exactly_is_listed() {
    let mut s = session();
    run(&mut s, "cornerComponent.add", json!({"glyph": "I", "points": [[0, 1]], "corner": "_corner.odd"}));
    run(&mut s, "capComponent.add", json!({"glyph": "I", "points": [[0, 2], [0, 3]], "cap": "_cap.even"}));
    run(&mut s, "cornerComponent.add", json!({"glyph": "H", "points": [[0, 0]], "corner": "_corner.odd"}));
    run(&mut s, "cornerComponent.setAlignment", json!({"glyph": "H", "corners": [0], "mode": "none"}));
    let before = drawn(&s, "I");
    let out = run(&mut s, "transform.mirrorHorizontal", json!({"glyphs": ["H", "I"]}));
    assert_eq!(out["inexact"], json!([{"glyph": "H", "layer": "m01", "hints": [0]}, {"glyph": "I", "layer": "m01", "hints": [1]}]));
    assert_eq!(drawn(&s, "I"), mirrored(&before, true), "a symmetric cap is mirrored all the same");
    let cap = cap_hint(&layer(&s, "I").info.hints[1]).unwrap().unwrap();
    assert_eq!((cap.node, cap.alignment, cap.scale.y), (0, CornerAlignment::Right, 1.0));
}

/// A negative scale flips them as the mirror buttons do; a path moved in part keeps its attachments and direction.
#[test]
fn a_negative_scale_flips_and_a_part_of_a_path_does_not() {
    let mut s = session();
    run(&mut s, "cornerComponent.add", json!({"glyph": "I", "points": [[0, 1]], "corner": "_corner.odd"}));
    let (corner, before) = (corners(&s, "I"), drawn(&s, "I"));
    run(&mut s, "transform.mirrorVertical", json!({"glyph": "I", "points": [[0, 2], [0, 3]], "origin": [0, 690]}));
    assert_eq!(corners(&s, "I"), corner);
    run(&mut s, "edit.undo", json!({}));
    let named: Vec<[usize; 2]> = (0..4).map(|n| [0, n]).collect();
    run(&mut s, "transform.scale", json!({"glyph": "I", "points": named, "x": -100, "y": 100}));
    assert_eq!(drawn(&s, "I"), mirrored(&before, true));
}

/// A counter without corners is reversed with the outer path that has them: a mirror turns the direction of both, and with
/// the outer path alone turned back the counter would be filled.
#[test]
fn a_counter_stays_opposite_to_an_outer_path_with_corners() {
    let area = |shape: &Shape| {
        let Shape::Path(p) = shape else { panic!("not a path") };
        p.nodes.iter().zip(p.nodes.iter().cycle().skip(1)).map(|(a, b)| a.x * b.y - b.x * a.y).sum::<f64>() / 2.0
    };
    for (id, horizontal) in MIRRORS {
        let mut s = session();
        s.edit("counter", |f| {
            let counter = lines(true, &[(50.0, 60.0), (50.0, 600.0), (120.0, 600.0), (120.0, 60.0)]);
            f.glyph_mut("I")?.layer_mut("m01").unwrap().shapes.push(counter);
            Ok(())
        })
        .unwrap();
        run(&mut s, "cornerComponent.add", json!({"glyph": "I", "points": [[0, 1]], "corner": "_corner.odd"}));
        let before = drawn(&s, "I");
        let areas = |s: &Session| layer(s, "I").shapes.iter().map(area).collect::<Vec<_>>();
        assert_eq!(areas(&s), [140_000.0, -37_800.0]);
        run(&mut s, id, json!({"glyph": "I"}));
        assert_eq!(areas(&s), [140_000.0, -37_800.0], "{id}");
        assert_eq!(drawn(&s, "I"), mirrored(&before, horizontal), "{id}");
    }
}
