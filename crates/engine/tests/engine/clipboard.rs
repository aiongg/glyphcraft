//! Clipboard and SVG outlines (M3.8): `edit.copy`, `edit.cut`, `edit.paste` and
//! `file.importOutlines`.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Anchor, Component, Guide, LayerSide, Node, NodeKind, Path, Shape};
use glyphcraft_testkit::{snapshot, temp_dir};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

/// `A` holds a closed square (shape 0), a component of `B` (1) and an open line path (2), the
/// anchor `top` and a local guide; its master has one global guide. `C` and `D` are empty.
fn session() -> Session {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        if let Some(m) = Arc::make_mut(&mut font.masters).first_mut() {
            m.guides.push(Guide { y: 500.0, ..Guide::default() });
        }
        let mut g = font.glyph_mut("A")?;
        let l = g.layer_mut("m01").unwrap();
        l.shapes.push(Shape::Path(Path::rect(0.0, 0.0, 100.0, 100.0)));
        l.shapes.push(Shape::Component(Component::new("B", 10.0, 0.0)));
        let line = |x, y| Node::new(x, y, NodeKind::Line);
        l.shapes.push(Shape::Path(Path::new(false, vec![line(200.0, 0.0), line(300.0, 0.0), line(300.0, 100.0)])));
        l.anchors.push(Anchor::new("top", 50.0, 700.0));
        l.info.guides.push(Guide { x: 20.0, angle: 90.0, ..Guide::default() });
        Ok(())
    })
    .unwrap();
    s
}

fn shapes(s: &Session, glyph: &str) -> Vec<Shape> {
    s.font().unwrap().glyph(glyph).unwrap().layer("m01").unwrap().shapes.clone()
}

fn nodes(shape: &Shape) -> Vec<(f64, f64, NodeKind)> {
    match shape {
        Shape::Path(p) => p.nodes.iter().map(|n| (n.x, n.y, n.kind)).collect(),
        other => panic!("not a path: {other:?}"),
    }
}

/// The on-curve points of a path, sorted.
fn corners(shape: &Shape) -> Vec<(f64, f64)> {
    let Shape::Path(p) = shape else { panic!("not a path: {shape:?}") };
    let mut v: Vec<(f64, f64)> = p.nodes.iter().filter(|n| n.on_curve()).map(|n| (n.x, n.y)).collect();
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v
}

fn closed(shape: &Shape) -> bool {
    matches!(shape, Shape::Path(p) if p.closed)
}

fn svg(body: &str) -> String {
    format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1000 1000">{body}</svg>"#)
}

#[test]
fn copy_then_paste_gives_the_same_shapes() {
    let mut s = session();
    let copied = run(&mut s, "edit.copy", json!({"glyph": "A"}));
    let (text, drawing) = (copied["json"].as_str().unwrap().to_string(), copied["svg"].as_str().unwrap().to_string());
    assert!(copied.get("skipped").is_none());
    // Copy is a query: no undo step.
    assert_eq!(s.doc().unwrap().history.undo.len(), 1);

    let v = run(&mut s, "edit.paste", json!({"glyph": "C", "json": text}));
    assert_eq!(v["pasted"], 5, "three shapes, an anchor and a guide: {v}");
    assert_eq!(v["flavour"], "json");
    assert_eq!(v["outOfBounds"], false);
    assert_eq!(v["selection"]["shapes"], json!([0, 1, 2]));
    assert_eq!(v["selection"]["anchors"], json!(["top"]));
    assert_eq!(v["selection"]["guides"], json!([{"scope": "local", "index": 0}]));
    let font = s.font().unwrap();
    let (a, c) = (font.glyph("A").unwrap().layer("m01").unwrap(), font.glyph("C").unwrap().layer("m01").unwrap());
    assert_eq!(c.shapes, a.shapes);
    assert_eq!(c.anchors, a.anchors);
    assert_eq!(c.info.guides, a.info.guides);
    assert_eq!(s.doc().unwrap().history.undo.last().unwrap().label.as_ref(), "Paste");
    run(&mut s, "edit.undo", json!({}));
    assert!(shapes(&s, "C").is_empty(), "the paste is one undo step");

    // The SVG flavour pastes back at the copied coordinates; the empty component adds nothing.
    let v = run(&mut s, "edit.paste", json!({"glyph": "D", "svg": drawing}));
    assert_eq!(v["flavour"], "svg");
    let d = shapes(&s, "D");
    assert_eq!(d.len(), 2, "{d:?}");
    assert_eq!(nodes(&d[0]), nodes(&shapes(&s, "A")[0]));
    assert!(closed(&d[0]));
    assert_eq!(nodes(&d[1]), nodes(&shapes(&s, "A")[2]));
    assert!(!closed(&d[1]));

    // The same text through `text`: told apart by its content.
    let v = run(&mut s, "edit.paste", json!({"glyph": "E", "text": copied["json"]}));
    assert_eq!(v["flavour"], "json");
    let v = run(&mut s, "edit.paste", json!({"glyph": "F", "text": copied["svg"]}));
    assert_eq!(v["flavour"], "svg");
    // `json` wins over `svg`; `svg` is the fallback for a fragment that cannot be read.
    let v = run(&mut s, "edit.paste", json!({"glyph": "G", "json": copied["json"], "svg": copied["svg"]}));
    assert_eq!(v["flavour"], "json");
    let v = run(&mut s, "edit.paste", json!({"glyph": "H", "json": "{not json", "svg": copied["svg"]}));
    assert_eq!(v["flavour"], "svg");

    // Global guides go back to the master.
    let copied = run(&mut s, "edit.copy", json!({"glyph": "A", "guides": [{"scope": "global", "index": 0}]}));
    let v = run(&mut s, "edit.paste", json!({"glyph": "I", "json": copied["json"]}));
    assert_eq!(v["selection"]["guides"], json!([{"scope": "global", "index": 1}]));
    assert_eq!(s.font().unwrap().default_master().unwrap().guides.len(), 2);
}

#[test]
fn a_partly_selected_path_is_copied_as_open_paths() {
    let mut s = session();
    let paste_into = |s: &mut Session, glyph: &str, targets: Value| {
        let mut params = targets;
        params["glyph"] = json!("A");
        let copied = run(s, "edit.copy", params);
        run(s, "edit.paste", json!({"glyph": glyph, "json": copied["json"]}));
        shapes(s, glyph)
    };
    let line = |x, y| (x, y, NodeKind::Line);

    // Nodes 0, 1 and 2 of the square select two segments: one open path along them.
    let c = paste_into(&mut s, "C", json!({"points": [[0, 0], [0, 1], [0, 2]]}));
    assert_eq!(c.len(), 1);
    assert!(!closed(&c[0]));
    assert_eq!(nodes(&c[0]), vec![line(0.0, 0.0), line(100.0, 0.0), line(100.0, 100.0)]);

    // A run across the closing segment stays one path.
    let d = paste_into(&mut s, "D", json!({"points": [[0, 3], [0, 0], [0, 1]]}));
    assert_eq!(d.len(), 1);
    assert_eq!(nodes(&d[0]), vec![line(0.0, 100.0), line(0.0, 0.0), line(100.0, 0.0)]);

    // Every on-curve node selected: the whole closed path.
    let e = paste_into(&mut s, "E", json!({"points": [[0, 0], [0, 1], [0, 2], [0, 3]]}));
    assert_eq!(e, vec![shapes(&s, "A")[0].clone()]);

    // A segment named directly, and an anchor with it.
    let f = paste_into(&mut s, "F", json!({"segments": [[2, 2]], "anchors": ["top"]}));
    assert_eq!(nodes(&f[0]), vec![line(300.0, 0.0), line(300.0, 100.0)]);
    assert_eq!(s.font().unwrap().glyph("F").unwrap().layer("m01").unwrap().anchors.len(), 1);

    // A lone node makes no segment: nothing to copy.
    assert!(s.execute("edit.copy", &json!({"glyph": "A", "points": [[0, 0]]})).is_err());
}

#[test]
fn cut_copies_then_deletes_as_one_undo_step() {
    let mut s = session();
    let v = run(&mut s, "edit.cut", json!({"glyph": "A", "shapes": [0], "anchors": ["top"]}));
    assert!(v["json"].as_str().unwrap().contains("glyphcraft-clipboard"));
    assert!(v["svg"].as_str().unwrap().contains("<path"));
    let a = s.font().unwrap().glyph("A").unwrap().layer("m01").unwrap().clone();
    assert_eq!(a.shapes.len(), 2);
    assert!(a.anchors.is_empty());
    assert_eq!(s.doc().unwrap().history.undo.last().unwrap().label.as_ref(), "Cut");
    run(&mut s, "edit.paste", json!({"glyph": "C", "json": v["json"]}));
    assert_eq!(shapes(&s, "C"), vec![Shape::Path(Path::rect(0.0, 0.0, 100.0, 100.0))]);
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(shapes(&s, "A").len(), 3, "one undo step brings the cut shape back");
}

#[test]
fn paste_places_rounds_and_reports_far_outside() {
    let mut s = session();
    let far = svg(r#"<rect x="5000.4" y="0" width="100.2" height="100"/>"#);
    let v = run(&mut s, "edit.paste", json!({"glyph": "C", "svg": far}));
    assert_eq!(v["outOfBounds"], true, "{v}");
    let b: Vec<f64> = v["bounds"].as_array().unwrap().iter().map(|n| n.as_f64().unwrap()).collect();
    assert_eq!(b, vec![5000.0, 700.0, 5101.0, 800.0], "rounded to the grid of 1");
    let c: Vec<f64> = v["correction"].as_array().unwrap().iter().map(|n| n.as_f64().unwrap()).collect();
    assert_eq!(c, vec![-5000.0, -700.0]);

    // `at` puts the box's bottom left there, then the grid rounds.
    let v = run(&mut s, "edit.paste", json!({"glyph": "D", "svg": far, "at": [50.6, 0]}));
    assert_eq!(v["outOfBounds"], false);
    assert!(v.get("correction").is_none());
    assert_eq!(corners(&shapes(&s, "D")[0]), vec![(51.0, 0.0), (51.0, 100.0), (151.0, 0.0), (151.0, 100.0)]);

    // A grid of 0 keeps fractions; a grid of 10 rounds to tens.
    s.edit("grid", |font| {
        Arc::make_mut(&mut font.info).settings.grid_length = Some(0.0);
        Ok(())
    })
    .unwrap();
    run(&mut s, "edit.paste", json!({"glyph": "E", "svg": far}));
    let xs: Vec<f64> = corners(&shapes(&s, "E")[0]).iter().map(|p| p.0).collect();
    assert!((xs[0] - 5000.4).abs() < 1e-9 && (xs[3] - 5100.6).abs() < 1e-9, "{xs:?}");
    s.edit("grid", |font| {
        Arc::make_mut(&mut font.info).settings.grid_length = Some(10.0);
        Ok(())
    })
    .unwrap();
    run(&mut s, "edit.paste", json!({"glyph": "F", "svg": far}));
    assert_eq!(corners(&shapes(&s, "F")[0]), vec![(5000.0, 700.0), (5000.0, 800.0), (5100.0, 700.0), (5100.0, 800.0)]);
}

#[test]
fn an_svg_drawing_pastes_as_outlines_with_styling_dropped() {
    let mut s = session();
    let drawing = svg(r#"<rect x="100" y="100" width="200" height="300" fill="red"/>
        <circle cx="500" cy="500" r="100"/>
        <path d="M 600 800 A 100 100 0 0 1 800 800 Z"/>
        <g transform="translate(100 0)"><g transform="scale(2)"><rect x="0" y="0" width="10" height="5"/></g></g>"#);
    let v = run(&mut s, "edit.paste", json!({"glyph": "C", "text": drawing}));
    assert_eq!(v["pasted"], 4);
    assert_eq!(v["flavour"], "svg");
    assert_eq!(v["outOfBounds"], false);
    assert!(v["notes"].as_str().unwrap().contains("fill"), "{v}");
    let c = shapes(&s, "C");
    assert_eq!(corners(&c[0]), vec![(100.0, 400.0), (100.0, 700.0), (300.0, 400.0), (300.0, 700.0)]);
    for curved in [&c[1], &c[2]] {
        assert!(closed(curved));
        assert!(nodes(curved).iter().any(|n| n.2 == NodeKind::Curve), "{curved:?}");
    }
    assert_eq!(corners(&c[3]), vec![(100.0, 790.0), (100.0, 800.0), (120.0, 790.0), (120.0, 800.0)]);
}

#[test]
fn hostile_clipboard_text_fails_with_a_message_and_changes_nothing() {
    let mut s = session();
    s.edit("lock", |font| {
        let mut z = font.glyph_mut("Z")?;
        z.layer_mut("m01").unwrap().shapes.push(Shape::Path(Path::rect(0.0, 0.0, 10.0, 10.0)));
        z.info.locked = true;
        Ok(())
    })
    .unwrap();
    let deep = svg(&format!("{}{}", "<g>".repeat(10_000), "</g>".repeat(10_000)));
    let huge = svg(r#"<rect width="1e300" height="10"/>"#);
    let long = svg(&format!(r#"<path d="M0 0{}Z"/>"#, " L1 1".repeat(2_100_000)));
    let self_component = r#"{"format": "glyphcraft-clipboard", "version": 1, "shapes": [{"component": {"glyph": "C"}}]}"#;
    let cases = [
        json!({"glyph": "C", "svg": deep}),
        json!({"glyph": "C", "svg": huge}),
        json!({"glyph": "C", "svg": long}),
        json!({"glyph": "C", "svg": "<svg"}),
        json!({"glyph": "C", "svg": svg("")}),
        json!({"glyph": "C", "json": r#"{"format": "glyphcraft-clipboard", "version": 99}"#}),
        json!({"glyph": "C", "json": r#"{"format": "glyphcraft-clipboard", "version": 1, "shapes": [{"path": {"closed": true, "nodes": [{"x": 1e300, "y": 0, "type": "line"}]}}]}"#}),
        json!({"glyph": "C", "json": self_component}),
        json!({"glyph": "C", "text": "hello"}),
        json!({"glyph": "C"}),
        json!({"glyph": "C", "svg": svg(r#"<rect width="10" height="10"/>"#), "at": [1e300, 0]}),
        json!({"glyph": "C", "svg": svg(r#"<rect width="10" height="10"/>"#), "shapes": [0]}),
        json!({"glyph": "Z", "svg": svg(r#"<rect width="10" height="10"/>"#)}),
        json!({"glyph": "nope", "svg": svg(r#"<rect width="10" height="10"/>"#)}),
    ];
    for params in cases {
        let before = snapshot(&s);
        let err = match s.execute("edit.paste", &params) {
            Ok(v) => panic!("a hostile paste succeeded: {v}"),
            Err(e) => e,
        };
        assert!(!err.to_string().is_empty());
        assert_eq!(snapshot(&s), before, "a failed paste changed the session: {err}");
    }
    // A locked glyph can be copied from, not cut from.
    assert!(s.execute("edit.copy", &json!({"glyph": "Z"})).is_ok());
    let before = snapshot(&s);
    assert!(s.execute("edit.cut", &json!({"glyph": "Z"})).is_err());
    assert_eq!(snapshot(&s), before);
}

#[test]
fn import_outlines_matches_files_to_glyphs_by_name() {
    let dir = temp_dir("import-outlines");
    let write = |name: &str, text: &str| {
        let path = dir.join(name);
        std::fs::write(&path, text).unwrap();
        path.to_string_lossy().into_owned()
    };
    let tall = svg(r#"<rect x="0" y="0" width="100" height="800" fill="black"/>"#);
    let a = write("A.svg", &tall);
    let new = write("newglyph.svg", &tall);
    // `B` exists, so the broken file is read and fails rather than going unmatched.
    let broken = write("B.svg", "<svg");
    let small =
        write("small.svg", r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100"><rect x="0" y="0" width="10" height="80"/></svg>"#);
    let mut s = Session::with_document();

    let v = run(&mut s, "file.importOutlines", json!({"files": [a, new, broken]}));
    assert_eq!(v["imported"].as_array().unwrap().len(), 1, "{v}");
    assert_eq!(v["imported"][0]["glyph"], "A");
    assert_eq!(v["imported"][0]["paths"], 1);
    assert!(v["imported"][0]["notes"].as_str().unwrap().contains("fill"));
    assert_eq!(v["unmatched"], json!([new]));
    assert_eq!(v["failed"][0]["file"], json!(broken));
    assert_eq!(v["added"], json!([]));
    // One font unit per SVG unit. The box is as high as the letter field, so its top is at the ascender (800).
    assert_eq!(corners(&shapes(&s, "A")[0]), vec![(0.0, 0.0), (0.0, 800.0), (100.0, 0.0), (100.0, 800.0)]);
    run(&mut s, "edit.undo", json!({}));
    assert!(shapes(&s, "A").is_empty(), "the import is one undo step");

    let v = run(&mut s, "file.importOutlines", json!({"files": [new], "onMissingGlyph": "add"}));
    assert_eq!(v["added"], json!(["newglyph"]));
    assert_eq!(shapes(&s, "newglyph").len(), 1);

    // An explicit glyph bypasses the names; `em` fits the drawing's box to the em.
    run(&mut s, "file.importOutlines", json!({"files": [small.clone()], "glyphs": ["B"], "scale": "em"}));
    assert_eq!(corners(&shapes(&s, "B")[0]), vec![(0.0, 0.0), (0.0, 800.0), (100.0, 0.0), (100.0, 800.0)]);
    run(&mut s, "file.importOutlines", json!({"files": [small], "glyphs": ["C"]}));
    assert_eq!(corners(&shapes(&s, "C")[0]), vec![(0.0, 0.0), (0.0, 80.0), (10.0, 0.0), (10.0, 80.0)], "it stands on the baseline");

    for bad in [
        json!({"files": [broken]}),
        json!({"files": [a.clone(), a.clone()], "glyphs": ["A"]}),
        json!({"files": []}),
        json!({"files": [a.clone()], "onMissingGlyph": "ask"}),
        json!({"files": [a.clone()], "scale": "huge"}),
    ] {
        let before = snapshot(&s);
        assert!(s.execute("file.importOutlines", &bad).is_err(), "{bad}");
        assert_eq!(snapshot(&s), before);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A drawing as high as the letter field (800 to -200) keeps its place in it, any other one stands on the baseline: from a
/// file and from the clipboard alike.
#[test]
fn drawings_of_other_apps_stand_where_a_letter_does() {
    let dir = temp_dir("import-place");
    let svg = |head: &str, d: &str| format!(r#"<svg xmlns="http://www.w3.org/2000/svg" {head}><path d="{d}"/></svg>"#);
    let eps = |height: u32, bottom: u32| {
        format!("%!PS-Adobe-3.0 EPSF-3.0\n%%BoundingBox: 0 0 600 {height}\n%%EndComments\n50 {bottom} 400 300 rectfill\n%%EOF\n")
    };
    let cases = [
        ("a letter in the field", svg(r#"viewBox="0 0 600 1000""#, "M50 100H450V800H50Z"), (0.0, 700.0)),
        ("a comma in the field", svg(r#"viewBox="0 0 600 1000""#, "M50 700H450V950H50Z"), (-150.0, 100.0)),
        ("a field that begins elsewhere", svg(r#"viewBox="0 500 600 1000""#, "M50 600H450V1300H50Z"), (0.0, 700.0)),
        ("a field in whole points", svg(r#"viewBox="0 0 600 999.6""#, "M50 700H450V950H50Z"), (-150.0, 100.0)),
        ("a page as high as the letter", svg(r#"viewBox="0 0 600 700""#, "M50 0H450V700H50Z"), (0.0, 700.0)),
        ("a sheet of paper", svg(r#"width="595" height="842""#, "M50 300H450V500H50Z"), (0.0, 200.0)),
        ("a page higher than the field", svg(r#"viewBox="0 0 2000 2000""#, "M50 1500H450V1900H50Z"), (0.0, 400.0)),
        // The curve stands on the line, not its handles.
        ("a round bottom", svg(r#"viewBox="0 0 600 700""#, "M0 0C0 400 100 400 100 0Z"), (-100.0, 300.0)),
        ("an EPS page", eps(500, 100), (0.0, 300.0)),
        ("an EPS in the field", eps(1000, 100), (-100.0, 200.0)),
    ];
    let mut s = Session::with_document();
    let reach = |s: &Session| {
        let ys: Vec<f64> = shapes(s, "A").iter().flat_map(nodes).map(|n| n.1).collect();
        (ys.iter().copied().fold(f64::INFINITY, f64::min), ys.iter().copied().fold(f64::NEG_INFINITY, f64::max))
    };
    for (what, text, expected) in &cases {
        let file = dir.join("My logo.svg");
        std::fs::write(&file, text).unwrap();
        run(&mut s, "file.importOutlines", json!({"files": [file.to_string_lossy()], "glyphs": ["A"]}));
        assert_eq!(reach(&s), *expected, "{what}");
        run(&mut s, "edit.undo", json!({}));
        // The clipboard carries no EPS.
        if text.starts_with("<svg") {
            run(&mut s, "edit.paste", json!({"glyph": "A", "text": text}));
            assert_eq!(reach(&s), *expected, "{what}, pasted");
            run(&mut s, "edit.undo", json!({}));
        }
    }

    // What was copied here keeps its coordinates, also under the baseline.
    let comma = json!([{"x": 0, "y": -150}, {"x": 100, "y": -150}, {"x": 50, "y": -20}]);
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": comma, "closed": true}));
    let copied = run(&mut s, "edit.cut", json!({"glyph": "A"}));
    run(&mut s, "edit.paste", json!({"glyph": "A", "text": copied["svg"]}));
    assert_eq!(reach(&s), (-150.0, -20.0));
    for _ in 0..3 {
        run(&mut s, "edit.undo", json!({}));
    }

    // One that would leave the range of coordinates on the baseline is refused. The background takes a drawing as well.
    let file = dir.join("side.svg");
    std::fs::write(&file, svg(r#"viewBox="0 0 100 100""#, "M0 -999000H10V999000H0Z")).unwrap();
    let file = file.to_string_lossy().into_owned();
    assert!(s.execute("file.importOutlines", &json!({"files": [file], "glyphs": ["A"]})).is_err());
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(s.execute("edit.paste", &json!({"glyph": "A", "svg": text})).is_err());
    std::fs::write(&file, &cases[0].1).unwrap();
    run(&mut s, "file.importOutlines", json!({"files": [file], "glyphs": ["A"], "side": "background"}));
    let layer = &s.font().unwrap().glyph("A").unwrap().layers[0];
    assert_eq!((layer.shapes.len(), layer.parts(LayerSide::Background).shapes.len()), (0, 1));
    assert!(s.execute("file.importOutlines", &json!({"files": [file], "glyphs": ["A"], "side": "left"})).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

// ── Text from other font editors: GLIF and `.glyphs` (H9.clip.1) ────────────────────────────────

const GLIF: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<glyph name="X" format="2">
  <advance width="500"/>
  <anchor x="250" y="700" name="top"/>
  <outline>
    <contour>
      <point x="0" y="0" type="line"/>
      <point x="100" y="0" type="line"/>
      <point x="100" y="100" type="line"/>
    </contour>
    <component base="B" xOffset="30"/>
  </outline>
</glyph>
"#;

/// A `.glyphs` glyph dictionary with a triangle on the layer `layer`.
fn glyphs_glyph(name: &str, layer: &str) -> String {
    format!(
        "{{\nglyphname = {name};\nlayers = (\n{{\nlayerId = {layer};\nshapes = (\n{{\nclosed = 1;\nnodes = (\n(500,0,l),\n(300,700,l),\n(100,0,l)\n);\n}}\n);\nwidth = 600;\n}}\n);\n}}"
    )
}

const TRIANGLE: [(f64, f64); 3] = [(100.0, 0.0), (300.0, 700.0), (500.0, 0.0)];

#[test]
fn a_glif_pastes_its_contour_component_and_anchor() {
    let mut s = session();
    let v = run(&mut s, "edit.paste", json!({"glyph": "C", "text": GLIF}));
    assert_eq!(v["flavour"], "glif", "{v}");
    assert_eq!(v["pasted"], 3, "a contour, a component and an anchor: {v}");
    let pasted = shapes(&s, "C");
    assert_eq!(pasted.len(), 2);
    assert!(closed(&pasted[0]));
    assert_eq!(corners(&pasted[0]), [(0.0, 0.0), (100.0, 0.0), (100.0, 100.0)]);
    let Shape::Component(c) = &pasted[1] else { panic!("not a component: {:?}", pasted[1]) };
    assert_eq!(c.glyph, "B");
    let [.., dx, dy] = c.affine().as_coeffs();
    assert_eq!((dx, dy), (30.0, 0.0));
    let layer = s.font().unwrap().glyph("C").unwrap().layer("m01").unwrap().clone();
    assert_eq!(layer.anchors.iter().map(|a| (a.name.as_str(), a.x, a.y)).collect::<Vec<_>>(), [("top", 250.0, 700.0)]);
}

#[test]
fn a_copied_glif_pastes_into_another_glyph_with_equal_nodes() {
    let mut s = session();
    let copied = run(&mut s, "edit.copy", json!({"glyph": "A"}));
    let glif = copied["glif"].as_str().unwrap_or_else(|| panic!("no glif flavour: {copied}")).to_string();
    assert!(glif.contains("<glyph") && glif.contains("format=\"2\""), "{glif}");

    let v = run(&mut s, "edit.paste", json!({"glyph": "D", "glif": glif}));
    assert_eq!(v["flavour"], "glif");
    let (from, to) = (shapes(&s, "A"), shapes(&s, "D"));
    assert_eq!(to.len(), 3, "a square, a component and an open path: {to:?}");
    assert_eq!(nodes(&to[0]), nodes(&from[0]));
    assert_eq!(nodes(&to[2]), nodes(&from[2]));
    assert!(closed(&to[0]) && !closed(&to[2]));
    assert!(matches!(&to[1], Shape::Component(c) if c.glyph == "B"));
    let layer = s.font().unwrap().glyph("D").unwrap().layer("m01").unwrap().clone();
    assert!(layer.anchors.iter().any(|a| a.name == "top" && a.x == 50.0 && a.y == 700.0));
    assert_eq!(layer.info.guides.len(), 1, "the local guide comes along");
}

#[test]
fn glyphs_text_of_a_glyph_or_a_layer_pastes_into_the_layer() {
    let mut s = Session::with_document();
    let v = run(&mut s, "edit.paste", json!({"glyph": "A", "glyphs": glyphs_glyph("B", "m01")}));
    assert_eq!(v["flavour"], "glyphsText", "{v}");
    assert_eq!(v["pasted"], 1);
    let a = shapes(&s, "A");
    assert_eq!(a.len(), 1);
    assert!(closed(&a[0]));
    assert_eq!(corners(&a[0]), TRIANGLE);
    assert!(s.font().unwrap().glyph("B").unwrap().layer("m01").unwrap().shapes.is_empty(), "B is untouched");

    // A glyph copied from a font whose master has another id: its master layer is pasted.
    let v = run(&mut s, "edit.paste", json!({"glyph": "C", "text": glyphs_glyph("Q", "\"8E2A1C44-0B6D-4F7E-9A3B-2C1D5E6F7A8B\"")}));
    assert_eq!(v["flavour"], "glyphsText", "{v}");
    assert_eq!(corners(&shapes(&s, "C")[0]), TRIANGLE);

    // A bare layer, told apart from the other flavours by its content.
    let layer =
        "{\nshapes = (\n{\nclosed = 1;\nnodes = (\n(500,0,l),\n(300,700,l),\n(100,0,l)\n);\n},\n{\npos = (10,0);\nref = B;\n}\n);\nwidth = 600;\n}";
    let v = run(&mut s, "edit.paste", json!({"glyph": "D", "text": layer}));
    assert_eq!(v["flavour"], "glyphsText", "{v}");
    let d = shapes(&s, "D");
    assert_eq!(d.len(), 2);
    assert_eq!(corners(&d[0]), TRIANGLE);
    assert!(matches!(&d[1], Shape::Component(c) if c.glyph == "B"));
}

#[test]
fn a_list_of_glyphs_text_adds_new_glyphs() {
    let mut s = Session::with_document();
    let text = format!("(\n{},\n{}\n)", glyphs_glyph("A", "m01"), glyphs_glyph("B", "m01"));
    let v = run(&mut s, "edit.paste", json!({"text": text}));
    assert_eq!(v["flavour"], "glyphsText", "{v}");
    assert_eq!(v["pasted"], 2);
    let mut added: Vec<String> = v["glyphs"].as_array().unwrap().iter().map(|n| n.as_str().unwrap().to_string()).collect();
    added.sort();
    assert_eq!(added, ["A.001", "B.001"], "taken names get a counter suffix: {v}");
    assert_eq!(v["renamed"].as_array().unwrap().len(), 2);
    for name in ["A.001", "B.001"] {
        assert_eq!(corners(&shapes(&s, name)[0]), TRIANGLE, "{name}");
    }
    // One undo step removes both.
    run(&mut s, "edit.undo", json!({}));
    assert!(s.font().unwrap().glyph("A.001").is_none() && s.font().unwrap().glyph("B.001").is_none());
}

#[test]
fn bad_glif_or_glyphs_text_fails_with_a_message_and_changes_nothing() {
    let mut s = session();
    let big_glif = format!("<glyph name=\"x\" format=\"2\">{}</glyph>", " ".repeat(5 << 20));
    let big_glyphs = format!("{{glyphname = x;{}}}", " ".repeat(5 << 20));
    let cases = [
        json!({"glyph": "C", "glif": "<glyph"}),
        json!({"glyph": "C", "glif": "<glyph name=\"x\" format=\"2\"><outline><contour>"}),
        json!({"glyph": "C", "glif": "<glyph name=\"x\" format=\"9\"/>"}),
        json!({"glyph": "C", "glif": "<notaglyph/>"}),
        json!({"glyph": "C", "text": "<glyph name=\"x\"><outline></glyph>"}),
        json!({"glyph": "C", "glyphs": "{glyphname = A; layers = ("}),
        json!({"glyph": "C", "glyphs": "{foo = bar;}"}),
        json!({"glyph": "C", "glyphs": "()"}),
        json!({"glyph": "C", "glyphs": "(1, 2)"}),
        json!({"glyph": "C", "glyphs": "{glyphname = C; layers = ({layerId = m01; shapes = ({ref = C;}); width = 600;});}"}),
        json!({"glyph": "C", "glif": big_glif}),
        json!({"glyph": "C", "glyphs": big_glyphs}),
        json!({"glif": GLIF}),
    ];
    for params in cases {
        let before = snapshot(&s);
        let err = match s.execute("edit.paste", &params) {
            Ok(v) => panic!("a bad paste succeeded: {v}"),
            Err(e) => e,
        };
        assert!(!err.to_string().is_empty());
        assert_eq!(snapshot(&s), before, "a failed paste changed the session: {err}");
    }
    // Layers that each name another master: refused by a limit, not compared one with another without end.
    let layers: Vec<String> = (0..2_000).map(|i| format!("{{layerId = x{i};}}")).collect();
    let many = format!("{{glyphname = x; layers = ({});}}", layers.join(","));
    let err = s.execute("edit.paste", &json!({"glyph": "C", "glyphs": many})).unwrap_err();
    assert!(err.to_string().contains("masters"), "{err}");
    let err = s
        .execute("edit.paste", &json!({"glyph": "C", "glif": format!("<glyph name=\"x\" format=\"2\">{}</glyph>", " ".repeat(5 << 20))}))
        .unwrap_err();
    assert!(err.to_string().contains("MiB"), "{err}");
}

// ── Clipboard routing: edit.classifyClipboard and edit.pasteTarget ──────────────────────────────

fn flavour(s: &mut Session, text: &str) -> String {
    let v = s.query("edit.classifyClipboard", &json!({ "text": text })).unwrap();
    v["flavour"].as_str().unwrap().to_string()
}

#[test]
fn classify_names_each_kind_of_copied_text() {
    let mut s = session();
    let copied = s.query("edit.copy", &json!({"glyph": "A", "shapes": [0]})).unwrap();
    assert_eq!(flavour(&mut s, copied["json"].as_str().unwrap()), "drawing");
    assert_eq!(flavour(&mut s, copied["svg"].as_str().unwrap()), "svg");
    if let Some(glif) = copied["glif"].as_str() {
        assert_eq!(flavour(&mut s, glif), "glif");
    }
    let glyphs = s.query("edit.copy", &json!({"glyphs": ["A", "C"]})).unwrap();
    assert_eq!(flavour(&mut s, glyphs["json"].as_str().unwrap()), "glyphs");
    let attributes = s.query("edit.copyAttributes", &json!({"glyph": "A", "shapes": [0]})).unwrap();
    assert_eq!(flavour(&mut s, attributes["text"].as_str().unwrap()), "attributes");
    let rows = r#"{"glyphcraftRows": 1, "rows": [{"scope": "font", "kind": "field", "key": "designer", "value": "Someone"}]}"#;
    assert_eq!(flavour(&mut s, rows), "infoRows");
    assert_eq!(flavour(&mut s, "# entry: feature liga\nfeature liga {\nsub f i by fi;\n} liga;\n"), "featureEntries");
    assert_eq!(flavour(&mut s, "kerning-text\t1\nA\tV\t-50\n"), "kerningPairs");
    assert_eq!(flavour(&mut s, r#"{"other": 1}"#), "json");
    assert_eq!(flavour(&mut s, "{\nglyphname = A;\nlayers = ();\n}"), "glyphsDict");
    assert_eq!(flavour(&mut s, "just some words"), "text");
}

#[test]
fn copied_corner_components_classify_as_corners() {
    let mut s = session();
    let text = format!("{{\"format\": \"{}\", \"version\": 1, \"corners\": []}}", "glyphcraft-corners");
    assert_eq!(flavour(&mut s, &text), "corners");
}

#[test]
fn paste_target_picks_the_command_for_where_the_paste_goes() {
    let mut s = session();
    let glyphs = s.query("edit.copy", &json!({"glyphs": ["A"]})).unwrap()["json"].as_str().unwrap().to_string();
    let target = |s: &mut Session, extra: Value| {
        let mut params = json!({});
        params.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        s.query("edit.pasteTarget", &params).unwrap()
    };
    // Font View with copied glyphs: they go into the font.
    let v = target(&mut s, json!({"text": glyphs, "front": "fontView", "glyphs": ["B"]}));
    assert_eq!(v, json!({"command": "edit.paste", "params": {"text": glyphs}}));
    // Font View with glyphs selected and a drawing: nothing to add.
    let v = target(&mut s, json!({"flavour": "drawing", "front": "fontView", "glyphs": ["B"]}));
    assert_eq!(v["refused"], "Paste: the clipboard holds no copied glyphs to add to the font");
    // The canvas without an edited glyph refuses; with one, the drawing goes into it.
    let v = target(&mut s, json!({"flavour": "drawing", "front": "canvas"}));
    assert_eq!(v["refused"], "Paste: select a glyph first");
    let v = target(&mut s, json!({"flavour": "corners", "front": "canvas", "editedGlyph": "C", "points": [[0, 1]]}));
    assert_eq!(v, json!({"command": "edit.paste", "params": {"glyph": "C", "points": [[0, 1]]}}));
    // Plain text on the canvas: the host may paste the clipboard's PDF instead.
    let v = target(&mut s, json!({"text": "hello", "front": "canvas", "editedGlyph": "C"}));
    assert_eq!(v["readsPdf"], true);
    // Paste Special needs copied glyphs and opens its dialog.
    let v = target(&mut s, json!({"flavour": "svg", "front": "canvas", "editedGlyph": "C", "special": true}));
    assert_eq!(v["refused"], "Paste Special: the clipboard holds no copied glyphs");
    let v = target(&mut s, json!({"flavour": "glyphs", "front": "fontView", "glyphs": ["B", "C"], "special": true, "master": "m01"}));
    assert_eq!(v, json!({"dialog": "dialog.pasteSpecial", "params": {"targets": ["B", "C"], "master": "m01"}}));
    // Whether one copied glyph goes over one other: then the dialog begins with Selected Glyphs.
    let both = s.query("edit.copy", &json!({"glyphs": ["A", "B"]})).unwrap()["json"].as_str().unwrap().to_string();
    for (text, over, mode) in
        [(&glyphs, vec!["C"], Some("selected")), (&glyphs, vec!["A"], None), (&glyphs, vec!["C", "D"], None), (&both, vec!["C"], None)]
    {
        let v = target(&mut s, json!({"text": text, "front": "fontView", "glyphs": over, "special": true}));
        assert_eq!(v["params"].get("mode").and_then(Value::as_str), mode, "{over:?}");
    }
    let v = target(&mut s, json!({"text": glyphs, "front": "canvas", "editedGlyph": "C", "special": true}));
    assert_eq!(v["params"]["mode"], "selected");
    // On the canvas a copied glyph goes into the edited one.
    let v = target(&mut s, json!({"text": glyphs, "front": "canvas", "editedGlyph": "C"}));
    assert_eq!(v, json!({"command": "edit.paste", "params": {"glyph": "C", "intoGlyph": true, "text": glyphs}}));
    // Lists take their own kinds.
    let v = target(&mut s, json!({"text": "# entry: x", "front": "features"}));
    assert_eq!(v["command"], "font.features.pasteEntries");
    let v = target(&mut s, json!({"flavour": "infoRows", "front": "canvas", "editedGlyph": "C", "infoTarget": {"scope": "font"}}));
    assert_eq!(v, json!({"command": "font.info.pasteRows", "params": {"scope": "font"}}));
    let v = target(&mut s, json!({"flavour": "kerningPairs", "front": "kerning", "master": "m01"}));
    assert_eq!(v, json!({"dialog": "dialog.pasteKerningConflict", "params": {"direction": "ltr", "master": "m01"}}));
    let v = target(&mut s, json!({"flavour": "attributes", "front": "canvas", "editedGlyph": "A", "attributes": true, "targets": {"shapes": [0]}}));
    assert_eq!(v, json!({"command": "edit.pasteAttributes", "params": {"shapes": [0], "glyph": "A"}}));
    // Bad input is an error.
    assert!(s.query("edit.pasteTarget", &json!({"flavour": "nope", "front": "canvas"})).is_err());
    assert!(s.query("edit.pasteTarget", &json!({"flavour": "text", "front": "elsewhere"})).is_err());
    assert!(s.query("edit.pasteTarget", &json!({"front": "canvas"})).is_err());
}
