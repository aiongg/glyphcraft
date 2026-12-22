//! Pasting between fonts of different units per em: `edit.paste`, `edit.pasteSpecial`,
//! `edit.pasteAfter` and `edit.pasteAttributes` scale every length to the target's em, and
//! `scale: false` keeps the numbers. A pasted mask does what it did, in whatever format version the
//! two fonts are.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::plist::{Dict, Str, Value as Plist};
use glyphcraft_engine::model::{Anchor, Background, Component, Dimension, Family, Guide, Hint, Layer, Node, NodeKind, Path, Shape, Transform};
use glyphcraft_testkit::snapshot;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn stroked(mut path: Path, width: f64) -> Shape {
    path.info.attrs.stroke_width = Some(Dimension::Number(width));
    Shape::Path(path)
}

/// An open curve with handles.
fn curve() -> Path {
    let n = Node::new;
    Path::new(
        false,
        vec![n(15.0, 0.0, NodeKind::Line), n(15.0, 55.0, NodeKind::OffCurve), n(60.0, 101.0, NodeKind::OffCurve), n(115.0, 101.0, NodeKind::Curve)],
    )
}

fn hint(place: &str) -> Hint {
    let mut d = Dict::new();
    d.insert("place", Plist::String(Str::new(place)));
    Hint { family: Family::Glyphs, value: Plist::Dict(d) }
}

/// A font of 1000 units per em. `A`, 601 wide: a stroked curve, a half-size component of `B`, an anchor, a guide, a
/// hint, a background and a metrics key; its master has a global guide. `E`, 601 wide: a box from 50 to 351.
fn source() -> Session {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        Arc::make_mut(&mut font.masters)[0].guides.push(Guide { y: 505.0, ..Guide::default() });
        {
            let mut g = font.glyph_mut("A")?;
            g.info.metrics_keys.left = Some("=B+10".into());
            let l = g.layer_mut("m01").unwrap();
            l.width = 601.0;
            l.shapes.push(stroked(curve(), 31.0));
            let mut c = Component::new("B", 13.0, -9.0);
            if let Transform::Decomposed { scale, .. } = &mut c.transform {
                *scale = (0.5, 0.5);
            }
            l.shapes.push(Shape::Component(c));
            l.anchors.push(Anchor::new("top", 301.0, 701.0));
            l.info.guides.push(Guide { x: 11.0, y: -7.0, angle: 30.0, ..Guide::default() });
            l.info.hints.push(hint("{10, 21}"));
            l.info.background = Some(Background { shapes: vec![Shape::Path(Path::rect(1.0, 3.0, 5.0, 7.0))], ..Background::default() });
        }
        let mut g = font.glyph_mut("E")?;
        let l = g.layer_mut("m01").unwrap();
        l.width = 601.0;
        l.shapes.push(Shape::Path(Path::rect(50.0, 0.0, 351.0, 700.0)));
        Ok(())
    })
    .unwrap();
    s
}

/// An empty font of `units_per_em`.
fn target(units_per_em: u16) -> Session {
    let mut s = Session::with_document();
    s.edit("em", |font| {
        font.units_per_em = units_per_em;
        Ok(())
    })
    .unwrap();
    s
}

fn layer(s: &Session, glyph: &str) -> Layer {
    s.font().unwrap().glyph(glyph).unwrap().layer("m01").unwrap().clone()
}

fn path(shape: &Shape) -> &Path {
    match shape {
        Shape::Path(p) => p,
        other => panic!("not a path: {other:?}"),
    }
}

fn points(shape: &Shape) -> Vec<(f64, f64)> {
    path(shape).nodes.iter().map(|n| (n.x, n.y)).collect()
}

/// The offset and the scale of a component.
fn placed(shape: &Shape) -> ((f64, f64), (f64, f64)) {
    match shape {
        Shape::Component(Component { transform: Transform::Decomposed { pos, scale, .. }, .. }) => (*pos, *scale),
        other => panic!("not a component: {other:?}"),
    }
}

/// Least and greatest x of a path.
fn span(shape: &Shape) -> (f64, f64) {
    let xs = points(shape).into_iter().map(|p| p.0);
    (xs.clone().fold(f64::INFINITY, f64::min), xs.fold(f64::NEG_INFINITY, f64::max))
}

fn copied(s: &mut Session, p: Value) -> String {
    run(s, "edit.copy", p)["json"].as_str().unwrap().to_string()
}

#[test]
fn a_copied_drawing_is_scaled_to_the_target_em() {
    let guides = json!([{"scope": "local", "index": 0}, {"scope": "global", "index": 0}]);
    let text = copied(&mut source(), json!({"glyph": "A", "shapes": [0, 1], "anchors": ["top"], "guides": guides}));
    let mut s = target(2000);
    let v = run(&mut s, "edit.paste", json!({"glyph": "C", "json": text}));
    assert_eq!(v["scaled"], json!({"from": 1000, "to": 2000}), "{v}");
    let l = layer(&s, "C");
    assert_eq!(points(&l.shapes[0]), [(30.0, 0.0), (30.0, 110.0), (120.0, 202.0), (230.0, 202.0)]);
    assert_eq!(path(&l.shapes[0]).info.attrs.stroke_width, Some(Dimension::Number(62.0)));
    assert_eq!(placed(&l.shapes[1]), ((26.0, -18.0), (0.5, 0.5)), "the offset is a length, the scale is not");
    assert_eq!((l.anchors[0].x, l.anchors[0].y), (602.0, 1402.0));
    let g = &l.info.guides[0];
    assert_eq!((g.x, g.y, g.angle), (22.0, -14.0, 30.0));
    assert_eq!(s.font().unwrap().masters[0].guides[0].y, 1010.0);

    // `at` places the scaled drawing; its lowest and leftmost point is the component's.
    run(&mut s, "edit.paste", json!({"glyph": "D", "json": text, "at": [100, 50]}));
    let l = layer(&s, "D");
    assert_eq!(placed(&l.shapes[1]).0, (100.0, 50.0));
    assert_eq!(points(&l.shapes[0])[0], (104.0, 68.0));

    // The numbers as they are: on request, and for text that names no units per em.
    let nameless = text.replace("\"unitsPerEm\":1000,", "");
    assert_ne!(nameless, text);
    for (glyph, p) in [("F", json!({"glyph": "F", "json": text, "scale": false})), ("G", json!({"glyph": "G", "json": nameless}))] {
        let v = run(&mut s, "edit.paste", p);
        assert!(v.get("scaled").is_none(), "{v}");
        let l = layer(&s, glyph);
        assert_eq!(points(&l.shapes[0])[3], (115.0, 101.0));
        assert_eq!(path(&l.shapes[0]).info.attrs.stroke_width, Some(Dimension::Number(31.0)));
    }
}

#[test]
fn copied_glyphs_are_scaled_with_their_widths_hints_and_backgrounds() {
    let text = copied(&mut source(), json!({"glyphs": ["A"]}));
    let mut s = target(2000);
    let v = run(&mut s, "edit.paste", json!({"json": text}));
    assert_eq!((&v["glyphs"], &v["scaled"]), (&json!(["A.001"]), &json!({"from": 1000, "to": 2000})), "{v}");
    let l = layer(&s, "A.001");
    assert_eq!(l.width, 1202.0);
    assert_eq!(points(&l.shapes[0])[3], (230.0, 202.0));
    assert_eq!(l.info.hints[0].value.as_dict().unwrap().get("place").and_then(Plist::as_str), Some("{20, 42}"));
    assert_eq!(span(&l.info.background.as_ref().unwrap().shapes[0]).0, 2.0);
    let key = &s.font().unwrap().glyph("A.001").unwrap().info.metrics_keys.left;
    assert_eq!(key.as_deref(), Some("=B+10"), "a metrics key stays as written");

    let v = run(&mut s, "edit.paste", json!({"json": text, "scale": false}));
    assert_eq!((&v["glyphs"], layer(&s, "A.002").width), (&json!(["A.002"]), 601.0));

    // The same units per em: nothing is scaled or rounded.
    let mut same = target(1000);
    let v = run(&mut same, "edit.paste", json!({"json": text}));
    assert!(v.get("scaled").is_none(), "{v}");
    assert_eq!(layer(&same, "A.001"), layer(&source(), "A"));
}

#[test]
fn paste_special_and_paste_after_scale_too() {
    let text = copied(&mut source(), json!({"glyphs": ["E"]}));
    let with_box = || {
        let mut s = target(2000);
        s.edit("box", |font| {
            let mut g = font.glyph_mut("H")?;
            let l = g.layer_mut("m01").unwrap();
            l.width = 300.0;
            l.shapes.push(Shape::Path(Path::rect(10.0, 0.0, 110.0, 100.0)));
            Ok(())
        })
        .unwrap();
        s
    };
    // The source's side bearings are 50 and 250: 100 and 500 here, around a box 100 wide.
    let mut s = with_box();
    let p = json!({"json": text, "mode": "selected", "targets": ["H"], "parts": ["lsb", "rsb"]});
    let v = run(&mut s, "edit.pasteSpecial", p);
    assert_eq!(v["scaled"], json!({"from": 1000, "to": 2000}), "{v}");
    let l = layer(&s, "H");
    assert_eq!((span(&l.shapes[0]), l.width), ((100.0, 200.0), 700.0));
    // The whole glyph over the one of the same name, scaled and as it is.
    run(&mut s, "edit.pasteSpecial", json!({"json": text, "mode": "sameName"}));
    assert_eq!((span(&layer(&s, "E").shapes[0]), layer(&s, "E").width), ((100.0, 702.0), 1202.0));
    run(&mut s, "edit.pasteSpecial", json!({"json": text, "mode": "sameName", "scale": false}));
    assert_eq!((span(&layer(&s, "E").shapes[0]), layer(&s, "E").width), ((50.0, 351.0), 601.0));

    // After a glyph 300 wide: 300 + 100, and the advance grows by the scaled width.
    let mut s = with_box();
    let v = run(&mut s, "edit.pasteAfter", json!({"glyph": "H", "json": text}));
    assert_eq!((&v["scaled"], &v["width"]), (&json!({"from": 1000, "to": 2000}), &json!(1502.0)), "{v}");
    assert_eq!(span(&layer(&s, "H").shapes[1]), (400.0, 1002.0));
    let mut s = with_box();
    run(&mut s, "edit.pasteAfter", json!({"glyph": "H", "json": text, "scale": false}));
    assert_eq!((span(&layer(&s, "H").shapes[1]), layer(&s, "H").width), ((350.0, 651.0), 901.0));
}

#[test]
fn copied_strokes_are_scaled_and_never_to_nothing() {
    let mut from = source();
    from.edit("thin", |font| {
        let mut g = font.glyph_mut("C")?;
        g.layer_mut("m01").unwrap().shapes.push(stroked(curve(), 1.0));
        Ok(())
    })
    .unwrap();
    let mut text = |glyph: &str| run(&mut from, "edit.copyAttributes", json!({"glyph": glyph, "shapes": [0]}))["text"].as_str().unwrap().to_string();
    let (wide, thin) = (text("A"), text("C"));
    for (units_per_em, text, scale, width) in
        [(2000, &wide, true, 62.0), (2000, &wide, false, 31.0), (100, &wide, true, 3.0), (100, &thin, true, 0.1)]
    {
        let mut s = target(units_per_em);
        run(&mut s, "path.addRectangle", json!({"glyph": "A", "x": 0, "y": 0, "width": 50, "height": 50}));
        let v = run(&mut s, "edit.pasteAttributes", json!({"glyph": "A", "shapes": [0], "text": text, "scale": scale}));
        assert_eq!(v.get("scaled").is_some(), scale, "{v}");
        let l = layer(&s, "A");
        let Some(Dimension::Number(got)) = path(&l.shapes[0]).info.attrs.stroke_width else { panic!("no stroke") };
        assert!((got - width).abs() < 1e-9, "{units_per_em}: {got}, not {width}");
    }
}

#[test]
fn a_scaling_out_of_range_is_refused_and_changes_nothing() {
    let mut from = source();
    from.edit("far", |font| {
        let mut g = font.glyph_mut("C")?;
        g.layer_mut("m01").unwrap().shapes.push(Shape::Path(Path::rect(0.0, 0.0, 20_000.0, 10.0)));
        Ok(())
    })
    .unwrap();
    let drawing = copied(&mut from, json!({"glyph": "C"}));
    let glyphs = copied(&mut from, json!({"glyphs": ["C"]}));
    let mut s = target(2000);
    let before = snapshot(&s);
    let mut refused = |id: &str, p: Value, word: &str| {
        let e = s.execute(id, &p).unwrap_err().to_string();
        assert!(e.contains(word), "{id}: {e}");
        assert_eq!(snapshot(&s), before, "{id} changed the session");
    };
    refused("edit.paste", json!({"glyph": "D", "json": drawing}), "scale: false");
    refused("edit.paste", json!({"json": glyphs}), "scale: false");
    refused("edit.pasteSpecial", json!({"json": glyphs, "mode": "sameName"}), "scale: false");
    refused("edit.pasteAfter", json!({"glyph": "D", "json": glyphs}), "scale: false");
    // Units per em no font has, and an option that is no switch.
    refused("edit.paste", json!({"glyph": "D", "json": drawing.replace("\"unitsPerEm\":1000", "\"unitsPerEm\":0")}), "units per em");
    refused("edit.paste", json!({"glyph": "D", "json": drawing, "scale": 2}), "scale");

    run(&mut s, "edit.paste", json!({"glyph": "D", "json": drawing, "scale": false}));
    assert_eq!(span(&layer(&s, "D").shapes[0]), (0.0, 20_000.0));
}

/// A document of format `version` whose `A` is a box with a mask of value 2, which intersects in version 4 and
/// subtracts before it.
fn masked(version: u32) -> Session {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        font.source.glyphs_version = Some(version);
        let mut g = font.glyph_mut("A")?;
        let mut path = Path::rect(0.0, 0.0, 100.0, 100.0);
        path.info.attrs.mask = Some(2);
        g.layer_mut("m01").unwrap().shapes.push(Shape::Path(path));
        Ok(())
    })
    .unwrap();
    s
}

/// The mask value and the mode entry of the last shape of `glyph`.
fn mask(s: &Session, glyph: &str) -> (Option<u8>, Option<String>) {
    let l = layer(s, glyph);
    let attrs = &path(l.shapes.last().unwrap()).info.attrs;
    (attrs.mask, attrs.extra.get(Family::Native, "maskMode").and_then(Plist::as_str).map(str::to_string))
}

#[test]
fn a_pasted_mask_does_what_it_did_in_the_other_format_version() {
    let intersects = || (Some(2), Some("intersect".to_string()));
    for (from, to, want) in [(4, 3, intersects()), (3, 4, (Some(1), None)), (3, 2, (Some(2), None)), (4, 4, (Some(2), None))] {
        let mut source = masked(from);
        let drawing = copied(&mut source, json!({"glyph": "A"}));
        let glyphs = copied(&mut source, json!({"glyphs": ["A"]}));
        let attributes = run(&mut source, "edit.copyAttributes", json!({"glyph": "A", "shapes": [0]}))["text"].clone();
        let mut s = Session::with_document();
        s.edit("version", |font| {
            font.source.glyphs_version = Some(to);
            Ok(())
        })
        .unwrap();
        run(&mut s, "edit.paste", json!({"glyph": "C", "json": drawing}));
        run(&mut s, "edit.paste", json!({"json": glyphs}));
        run(&mut s, "edit.pasteAfter", json!({"glyph": "D", "json": glyphs}));
        run(&mut s, "edit.pasteSpecial", json!({"json": glyphs, "mode": "sameName"}));
        run(&mut s, "path.addRectangle", json!({"glyph": "E", "x": 0, "y": 0, "width": 50, "height": 50}));
        run(&mut s, "edit.pasteAttributes", json!({"glyph": "E", "shapes": [0], "text": attributes}));
        for glyph in ["C", "A.001", "D", "A", "E"] {
            assert_eq!(mask(&s, glyph), want, "version {from} to {to}: {glyph}");
        }
        // Text that names no version keeps the value.
        let nameless = drawing.replace(&format!("\"glyphsVersion\":{from},"), "");
        assert_ne!(nameless, drawing);
        run(&mut s, "edit.paste", json!({"glyph": "F", "json": nameless}));
        assert_eq!(mask(&s, "F"), (Some(2), None));
    }
}
