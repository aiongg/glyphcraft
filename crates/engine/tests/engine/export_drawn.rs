//! A UFO export with Decompose Smart Stuff on holds the outlines the compile draws
//! (`export.ufoSmartComponentsAsOutlines`, `export.ufoDecomposeSmartStuff`).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_engine::model::attach::{Attachment, CapHint, SegmentHint, attachment};
use glyphcraft_engine::model::corner::CornerHint;
use glyphcraft_engine::model::*;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn lines(closed: bool, points: &[(f64, f64)]) -> Shape {
    Shape::Path(Path::new(closed, points.iter().map(|&(x, y)| Node::new(x, y, NodeKind::Line)).collect()))
}

/// Adds `name` with one shape on each of the two masters.
fn add(font: &mut Font, name: &str, shapes: [Shape; 2], anchors: &[(&str, f64, f64)], hint: Option<Hint>) {
    font.add_glyph(name, Vec::new(), 600.0).unwrap();
    let mut g = font.glyph_mut(name).unwrap();
    for (master, shape) in ["m01", "m02"].into_iter().zip(shapes) {
        let l = g.layer_mut(master).unwrap();
        l.shapes = vec![shape];
        l.anchors = anchors.iter().map(|&(n, x, y)| Anchor::new(n, x, y)).collect();
        l.info.hints.extend(hint.clone());
    }
}

/// A square `width` wide, then `height` high.
fn rect(width: f64, height: f64) -> Shape {
    lines(true, &[(100.0, 0.0), (100.0 + width, 0.0), (100.0 + width, height), (100.0, height)])
}

/// The smart glyph `_part.bar`: Width 0 to 100, its pole layers 100 and 300 wide in Regular, 200 and
/// 600 wide in Bold; and `smart_host`, which uses it at Width 50.
fn add_smart(font: &mut Font) {
    let mut part = Glyph::new("_part.bar");
    let width = PartProperty { name: "Width".into(), bottom_value: 0.0, top_value: 100.0, bottom_name: None, top_name: None, extra: Extra::new() };
    part.info = GlyphInfoBox::new(GlyphInfo { parts: vec![width], ..Default::default() });
    for (master, id, top, w) in
        [("m01", "m01", false, 100.0), ("m01", "wide01", true, 300.0), ("m02", "m02", false, 200.0), ("m02", "wide02", true, 600.0)]
    {
        let mut l = Layer::new(master, 600.0);
        l.id = id.into();
        l.shapes.push(Shape::Path(Path::rect(0.0, 0.0, w, 50.0)));
        l.info = LayerInfoBox::new(LayerInfo {
            name: (id != master).then(|| id.to_string()),
            attrs: LayerAttrs { smart_poles: vec![SmartPole { property: "Width".into(), top }], ..Default::default() },
            ..Default::default()
        });
        part.layers.push(l);
    }
    font.glyphs.push(part);
    let mut c = Component::new("_part.bar", 0.0, 0.0);
    c.info = ComponentInfoBox::new(ComponentInfo { smart_values: vec![SmartValue { property: "Width".into(), value: 50.0 }], ..Default::default() });
    add(font, "smart_host", [Shape::Component(c.clone()), Shape::Component(c)], &[], None);
}

/// Two masters with one glyph for each construct, each drawn differently by the two.
fn font() -> Font {
    let mut font = Font::new("Drawn");
    let mut bold = font.masters[0].clone();
    bold.id = "m02".into();
    bold.name = "Bold".into();
    std::sync::Arc::make_mut(&mut font.masters).push(bold);
    let same = |s: Shape| [s.clone(), s];

    let corner = lines(false, &[(0.0, 50.0), (-50.0, 50.0), (-50.0, 0.0), (25.0, 0.0)]);
    add(&mut font, "_corner.one", same(corner), &[], None);
    let flag = lines(false, &[(0.0, 20.0), (-40.0, -30.0), (100.0, -30.0), (100.0, 20.0)]);
    add(&mut font, "_cap.flag", same(flag), &[("origin", 0.0, 0.0)], None);
    let ends = [("start", 0.0, 0.0), ("end", 200.0, 0.0)];
    add(&mut font, "_segment.wave", same(lines(false, &[(0.0, 0.0), (100.0, 30.0), (200.0, 0.0)])), &ends, None);
    let arrow = lines(true, &[(0.0, -10.0), (100.0, -10.0), (140.0, 0.0), (100.0, 10.0), (0.0, 10.0)]);
    add(&mut font, "_brush.arrow", same(arrow), &[("start", 0.0, 0.0), ("end", 100.0, 0.0)], None);

    let corners = CornerHint::new("_corner.one", 0, 0).to_hint();
    add(&mut font, "corner_host", [rect(300.0, 500.0), rect(400.0, 500.0)], &[], Some(corners));
    let cap = Attachment::Cap(CapHint { place: 40.0, ..CapHint::new("_cap.flag", 0, 1) }).to_hint();
    add(&mut font, "cap_host", [rect(80.0, 700.0), rect(120.0, 700.0)], &[], Some(cap));
    let stroke = |w: f64| lines(false, &[(0.0, 0.0), (w, 0.0)]);
    let segment = Attachment::Segment(SegmentHint::new("_segment.wave", 0, 1)).to_hint();
    add(&mut font, "segment_host", [stroke(400.0), stroke(500.0)], &[], Some(segment));
    let brush = Attachment::Brush(SegmentHint { copies: Some(3), ..SegmentHint::new("_brush.arrow", 0, 1) }).to_hint();
    add(&mut font, "brush_host", [stroke(300.0), stroke(350.0)], &[], Some(brush));

    add_smart(&mut font);
    add(&mut font, "pin_base", [rect(100.0, 50.0), rect(300.0, 50.0)], &[], None);
    let mut pinned = Component::new("pin_base", 10.0, 0.0);
    let plain = Shape::Component(pinned.clone());
    pinned.info.master_id = Some("m02".into());
    add(&mut font, "pin_host", [Shape::Component(pinned), plain], &[], None);
    font
}

const HOSTS: [&str; 6] = ["corner_host", "cap_host", "segment_host", "brush_host", "smart_host", "pin_host"];

/// The points of a layer's paths, path by path in no particular order, to a hundredth of a unit.
/// Panics on a component.
fn points(layer: &Layer) -> Vec<Vec<(i64, i64)>> {
    let mut out: Vec<Vec<(i64, i64)>> = layer
        .shapes
        .iter()
        .map(|s| {
            let Shape::Path(p) = s else { panic!("a component is left: {s:?}") };
            let mut pts: Vec<(i64, i64)> = p.nodes.iter().map(|n| ((n.x * 100.0).round() as i64, (n.y * 100.0).round() as i64)).collect();
            pts.sort_unstable();
            pts
        })
        .collect();
    out.sort_unstable();
    out
}

fn entries(out: &Value, what: &str) -> Option<u64> {
    out["losses"].as_array().unwrap().iter().find(|l| l["what"].as_str().unwrap().starts_with(what))?["entries"].as_u64()
}

fn opened(path: &str) -> Session {
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": path }));
    s
}

#[test]
fn an_export_holds_the_outlines_the_compile_draws() {
    let dir = glyphcraft_testkit::temp_dir("export-drawn");
    let source = font();
    let mut warnings = Vec::new();
    let drawn = glyphcraft_compile::prepare_source(&source, &mut warnings).into_owned();
    assert!(warnings.is_empty(), "{warnings:?}");
    let mut s = Session::new();
    s.add_document(source.clone(), None).unwrap();
    let before = s.font().unwrap().clone();

    let out = run(&mut s, "file.exportUfo", json!({"destination": dir.join("drawn")}));
    for what in ["corner components", "cap components", "segment components", "brushes", "smart components", "pinned components"] {
        assert_eq!(entries(&out, &format!("{what} written as outlines")), Some(2), "{what}: {out}");
    }
    assert!(*s.font().unwrap() == before, "the document keeps its data");

    let files = out["files"].as_array().unwrap();
    assert_eq!(files.len(), 2, "{out}");
    for file in files {
        let master = file["master"].as_str().unwrap();
        let back = opened(file["path"].as_str().unwrap());
        let font = back.font().unwrap();
        let id = font.masters[0].id.clone();
        for name in HOSTS {
            let layer = font.glyph(name).unwrap().layer(&id).unwrap();
            assert_eq!(points(layer), points(drawn.glyph(name).unwrap().layer(master).unwrap()), "{name} {master}");
            assert!(layer.info.hints.is_empty(), "{name} {master}: {:?}", layer.info.hints);
        }
    }

    // Off, everything stays as data.
    let out = run(&mut s, "file.exportUfo", json!({"destination": dir.join("kept"), "decomposeSmartStuff": false}));
    assert!(!out["losses"].to_string().contains("written as outlines"), "{out}");
    let back = opened(out["files"][0]["path"].as_str().unwrap());
    let font = back.font().unwrap();
    let id = font.masters[0].id.clone();
    let layer = |name: &str| font.glyph(name).unwrap().layer(&id).unwrap().clone();
    for name in ["corner_host", "cap_host", "segment_host", "brush_host"] {
        assert_eq!(layer(name).info.hints.len(), 1, "{name}");
    }
    let kept = |name: &str| attachment(&layer(name).info.hints[0]).unwrap().unwrap();
    assert!(matches!(kept("cap_host"), Attachment::Cap(c) if c.place == 40.0), "{:?}", kept("cap_host"));
    assert!(matches!(kept("brush_host"), Attachment::Brush(b) if b.copies == Some(3)), "{:?}", kept("brush_host"));
    for name in ["smart_host", "pin_host"] {
        assert!(matches!(layer(name).shapes[..], [Shape::Component(_)]), "{name}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// What cannot be drawn is named before and after the export, and `strict` writes nothing.
#[test]
fn an_export_names_what_it_leaves_out() {
    let dir = glyphcraft_testkit::temp_dir("export-left-out");
    let mut source = font();
    // Regular's stem end has no length, so the cap fails there; and a corner whose glyph does not exist.
    let flat = lines(true, &[(100.0, 0.0), (220.0, 0.0), (100.0, 700.0), (100.0, 700.0)]);
    source.glyph_mut("cap_host").unwrap().layer_mut("m01").unwrap().shapes = vec![flat];
    // At the end itself: placed out along the two sides, as the other master's is, the end would have a width.
    let at_the_end = Attachment::Cap(CapHint::new("_cap.flag", 0, 1)).to_hint();
    source.glyph_mut("cap_host").unwrap().layer_mut("m01").unwrap().info.hints = vec![at_the_end];
    let missing = CornerHint::new("_corner.gone", 0, 2).to_hint();
    source.glyph_mut("corner_host").unwrap().layer_mut("m01").unwrap().info.hints.push(missing);
    let mut s = Session::new();
    s.add_document(source, None).unwrap();

    let report = run(&mut s, "file.lossReport", json!({"exportUfo": true}));
    let destination = dir.join("strict");
    let err = s.execute("file.exportUfo", &json!({"destination": destination, "strict": true})).unwrap_err().to_string();
    assert!(err.contains("not fitted") && err.contains("does not exist"), "{err}");
    assert!(!destination.exists());

    let out = run(&mut s, "file.exportUfo", json!({"destination": dir.join("out")}));
    for what in ["corners, caps, segments or brushes left out", "corners, caps, segments or brushes not fitted"] {
        assert_eq!(entries(&out, what), Some(1), "{what}: {out}");
        assert_eq!(entries(&report, what), Some(1), "{what}: {report}");
        assert_eq!(entries(&json!({ "losses": report["fresh"] }), what), Some(1), "{what}: {report}");
    }
    assert!(out["losses"].to_string().contains("_cap.flag"), "{out}");
    // The corners that fit are counted, the missing one is not; the cap fails on one master,
    // so it is left out of both.
    assert_eq!(entries(&out, "corner components written as outlines"), Some(2), "{out}");
    assert_eq!(entries(&out, "cap components written as outlines"), None, "{out}");
    std::fs::remove_dir_all(&dir).unwrap();
}
