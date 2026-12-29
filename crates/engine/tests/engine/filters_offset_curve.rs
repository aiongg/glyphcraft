//! Offset Curve (M3.12): `filter.offsetCurve` and its export string.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{NodeKind, Shape};
use glyphcraft_geom::Shape as _;
use glyphcraft_testkit::{oval, rect};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn shapes(s: &mut Session, glyph: &str) -> Vec<Value> {
    run(s, "layer.inspect", json!({"glyph": glyph}))["shapes"].as_array().unwrap().clone()
}

/// The on-curve nodes of every path of a glyph's first master layer.
fn on_curve(s: &mut Session, glyph: &str) -> Vec<(f64, f64)> {
    shapes(s, glyph)
        .iter()
        .flat_map(|shape| shape["nodes"].as_array().unwrap().clone())
        .filter(|n| n["type"] != "offcurve")
        .map(|n| (n["x"].as_f64().unwrap(), n["y"].as_f64().unwrap()))
        .collect()
}

/// The box of the on-curve nodes: (left, bottom, right, top).
fn bounds(s: &mut Session, glyph: &str) -> (f64, f64, f64, f64) {
    on_curve(s, glyph)
        .into_iter()
        .fold((f64::MAX, f64::MAX, f64::MIN, f64::MIN), |(x0, y0, x1, y1), (x, y)| (x0.min(x), y0.min(y), x1.max(x), y1.max(y)))
}

fn font(s: &Session) -> Value {
    serde_json::to_value(s.font().unwrap()).unwrap()
}

/// `B`: a 100-unit square; `O`: an oval of four curves; `S`: an open line 100 units long.
fn fixture() -> Session {
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "B", "nodes": rect(0.0, 0.0, 100.0, 100.0)}));
    run(&mut s, "path.addPath", json!({"glyph": "O", "nodes": oval(250.0, 350.0, 200.0, 350.0)}));
    run(&mut s, "path.addPath", json!({"glyph": "S", "closed": false, "nodes": [{"x": 0, "y": 0}, {"x": 100, "y": 0}]}));
    s
}

#[test]
fn offset_curve_grows_shrinks_and_strokes() {
    let mut s = fixture();
    let v = run(&mut s, "filter.offsetCurve", json!({"glyph": "B", "horizontal": 10, "vertical": 10}));
    assert_eq!(v["glyphs"], json!(["B"]));
    assert_eq!(v["string"], "OffsetCurve;10;10;0;0.5;");
    assert_eq!(on_curve(&mut s, "B").len(), 4);
    assert_eq!(bounds(&mut s, "B"), (-10.0, -10.0, 110.0, 110.0));
    run(&mut s, "edit.undo", json!({}));

    run(&mut s, "filter.offsetCurve", json!({"glyph": "B", "horizontal": -10, "vertical": 20}));
    assert_eq!(bounds(&mut s, "B"), (10.0, -20.0, 90.0, 120.0));
    run(&mut s, "edit.undo", json!({}));

    // A closed path strokes into a frame: two paths.
    run(&mut s, "filter.offsetCurve", json!({"glyph": "B", "horizontal": 10, "vertical": 10, "makeStroke": true}));
    assert_eq!(shapes(&mut s, "B").len(), 2);
    assert_eq!(bounds(&mut s, "B"), (-10.0, -10.0, 110.0, 110.0));

    // An open path strokes into one closed path with its caps.
    run(&mut s, "filter.offsetCurve", json!({"glyph": "S", "horizontal": 10, "vertical": 10, "makeStroke": true, "capStyle": "square"}));
    let stroke = shapes(&mut s, "S");
    assert_eq!(stroke.len(), 1);
    assert_eq!(stroke[0]["closed"], true);
    assert_eq!(bounds(&mut s, "S"), (-10.0, -10.0, 110.0, 10.0));

    // Keep Compatible: the same nodes, moved.
    let before: Vec<Value> = shapes(&mut s, "O")[0]["nodes"].as_array().unwrap().clone();
    run(&mut s, "filter.offsetCurve", json!({"glyph": "O", "horizontal": 20, "vertical": 10, "keepCompatible": true}));
    let after: Vec<Value> = shapes(&mut s, "O")[0]["nodes"].as_array().unwrap().clone();
    assert_eq!(after.len(), before.len());
    assert!(before.iter().zip(&after).all(|(a, b)| a["type"] == b["type"] && a["smooth"] == b["smooth"]));
    assert_eq!(bounds(&mut s, "O"), (30.0, -10.0, 470.0, 710.0));
}

#[test]
fn the_export_string_and_the_parameters_give_the_same_font() {
    let same = |forms: &[(&str, Value)]| {
        let mut results = Vec::new();
        for (id, params) in forms {
            let mut s = fixture();
            run(&mut s, id, params.clone());
            results.push((shapes(&mut s, "B"), shapes(&mut s, "O"), shapes(&mut s, "S")));
        }
        let untouched = {
            let mut s = fixture();
            (shapes(&mut s, "B"), shapes(&mut s, "O"), shapes(&mut s, "S"))
        };
        assert_ne!(results[0].0, untouched.0, "the filter changed B");
        for (i, r) in results.iter().enumerate() {
            assert_eq!(r, &results[0], "form {i}: {}", forms[i].1);
        }
    };
    same(&[
        ("filter.offsetCurve", json!({"glyphs": ["B", "O", "S"], "horizontal": 12, "vertical": 8, "makeStroke": true, "position": 25})),
        ("filter.apply", json!({"glyphs": ["B", "O", "S"], "string": "OffsetCurve; 12; 8; 1; 0.25"})),
        ("filter.apply", json!({"glyphs": ["B", "O", "S"], "filter": "OffsetCurve", "args": ["12", "8", "1", "0.25"]})),
        (
            "filter.apply",
            json!({"glyphs": ["B", "O", "S"], "filter": "filter.offsetCurve", "args": {"horizontal": 12, "vertical": 8, "makeStroke": true, "position": 25}}),
        ),
        ("filter.apply", json!({"string": "OffsetCurve;12;8;1;0.25;include:B,O,S;"})),
    ]);
    same(&[
        ("filter.offsetCurve", json!({"glyphs": ["B", "O", "S"], "horizontal": 10, "vertical": 10, "autoStroke": true})),
        ("filter.apply", json!({"glyphs": ["B", "O", "S"], "string": "OffsetCurve;10;10;0;auto"})),
    ]);
    same(&[
        ("filter.offsetCurve", json!({"glyphs": ["B", "O"], "horizontal": -5, "vertical": 15})),
        ("filter.apply", json!({"glyphs": ["B", "O"], "string": "OffsetCurve;-5;15"})),
    ]);
}

#[test]
fn a_vertical_distance_left_out_is_the_horizontal_one() {
    let mut left_out = fixture();
    let mut given = fixture();
    let v = run(&mut left_out, "filter.offsetCurve", json!({"glyphs": ["B", "O", "S"], "horizontal": 12}));
    assert_eq!(v["string"], "OffsetCurve;12;12;0;0.5;");
    run(&mut given, "filter.offsetCurve", json!({"glyphs": ["B", "O", "S"], "horizontal": 12, "vertical": 12}));
    assert_eq!(font(&left_out), font(&given));
    assert_eq!(bounds(&mut left_out, "B"), (-12.0, -12.0, 112.0, 112.0));

    // The schema says so instead of giving a number.
    let list = run(&mut fixture(), "filter.list", json!({}));
    let entry = list["filters"].as_array().unwrap().iter().find(|f| f["command"] == "filter.offsetCurve").unwrap();
    let param = entry["params"].as_array().unwrap().iter().find(|p| p["key"] == "vertical").unwrap();
    assert_eq!((&param["default"], &param["sameAs"], &param["required"]), (&Value::Null, &json!("horizontal"), &json!(false)));

    // The export string with one value gives the same font.
    let mut from_string = fixture();
    run(&mut from_string, "filter.apply", json!({"glyphs": ["B", "O", "S"], "string": "OffsetCurve;12"}));
    assert_eq!(font(&from_string), font(&given));
}

/// The node kinds, the area and the perimeter of the paths of `glyph`'s first master layer.
fn measure(s: &Session, glyph: &str) -> (Vec<NodeKind>, f64, f64) {
    let font = s.font().unwrap();
    let layer = font.glyph(glyph).unwrap().layer("m01").unwrap();
    let (mut kinds, mut area, mut perimeter) = (Vec::new(), 0.0, 0.0);
    for shape in &layer.shapes {
        let Shape::Path(p) = shape else { continue };
        kinds.extend(p.nodes.iter().map(|n| n.kind));
        let bez = p.to_bez().unwrap();
        area += bez.area();
        perimeter += bez.perimeter(0.1);
    }
    (kinds, area, perimeter)
}

/// A circle of radius 200 about (300, 300) as four quadratic splines of two off-curve points each,
/// counter-clockwise.
fn quadratic_circle() -> Value {
    let corner = 200.0 / 22.5_f64.to_radians().cos();
    let at = |degrees: f64, r: f64| (300.0 + r * degrees.to_radians().cos(), 300.0 + r * degrees.to_radians().sin());
    let mut nodes = Vec::new();
    for k in 0..4 {
        let base = 90.0 * f64::from(k);
        let (x, y) = at(base + 22.5, 200.0);
        nodes.push(json!({"x": x, "y": y, "type": "qcurve", "smooth": true}));
        for d in [45.0, 90.0] {
            let (x, y) = at(base + d, corner);
            nodes.push(json!({"x": x, "y": y, "type": "offcurve"}));
        }
    }
    Value::Array(nodes)
}

/// Offset Curve and Make Stroke on a quadratic outline give quadratic splines only. The circle is
/// convex, so the grown area is A + P·d + π·d² and a stroke d to each side covers 2·P·d; the
/// result stays within half a unit of that all round.
#[test]
fn a_quadratic_outline_stays_quadratic() {
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "O", "nodes": quadratic_circle()}));
    let (_, a0, p0) = measure(&s, "O");
    let check = |s: &Session, expected: f64, what: &str| {
        let (kinds, area, perimeter) = measure(s, "O");
        assert!(!kinds.contains(&NodeKind::Curve), "{what}: {kinds:?}");
        assert!(kinds.contains(&NodeKind::QCurve), "{what}: {kinds:?}");
        assert!((area - expected).abs() <= 0.5 * perimeter, "{what}: area {area}, expected {expected}");
    };
    run(&mut s, "filter.offsetCurve", json!({"glyph": "O", "horizontal": 20}));
    check(&s, a0 + 20.0 * p0 + std::f64::consts::PI * 400.0, "grown");
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "filter.offsetCurve", json!({"glyph": "O", "horizontal": 10, "makeStroke": true}));
    check(&s, 20.0 * p0, "stroked");
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "filter.offsetCurve", json!({"glyph": "O", "horizontal": 10, "makeStroke": true, "keepCompatible": true}));
    check(&s, 20.0 * p0, "stroked, compatible");
}

#[test]
fn offset_curve_changes_only_the_paths_it_is_told() {
    let mut s = fixture();
    run(&mut s, "path.addPath", json!({"glyph": "B", "nodes": rect(300.0, 0.0, 400.0, 100.0)}));
    run(&mut s, "filter.offsetCurve", json!({"glyph": "B", "shapes": [1], "horizontal": 10}));
    assert_eq!(shapes(&mut s, "B").len(), 2);
    assert_eq!(bounds(&mut s, "B"), (0.0, -10.0, 410.0, 110.0), "the first path stays at 0");
    assert!(s.execute("filter.offsetCurve", &json!({"glyphs": ["B"], "shapes": [1], "horizontal": 10})).is_err());
    assert!(s.execute("filter.offsetCurve", &json!({"glyph": "B", "shapes": [9], "horizontal": 10})).is_err());
    assert!(s.execute("filter.roundCorners", &json!({"glyph": "B", "shapes": [1], "radius": 10})).is_err(), "this one takes nodes");
}

/// Red when the outline of a filter loses the color of the path it was made from, or two colors become one shape.
#[test]
fn overlapping_paths_of_two_colors_keep_them() {
    use glyphcraft_engine::model::Color;
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "B", "nodes": rect(0.0, 0.0, 300.0, 300.0)}));
    run(&mut s, "path.addPath", json!({"glyph": "B", "nodes": rect(200.0, 200.0, 500.0, 500.0)}));
    let colors = [Color::Rgba([1.0, 0.0, 0.0, 1.0]), Color::Rgba([0.0, 0.0, 1.0, 1.0])];
    s.edit("Color", |font| {
        for (shape, color) in font.glyph_mut("B").unwrap().layers[0].shapes.iter_mut().zip(colors) {
            let Shape::Path(path) = shape else { panic!("a path") };
            path.info.attrs.fill_color = Some(color);
        }
        Ok(())
    })
    .unwrap();
    run(&mut s, "filter.offsetCurve", json!({"glyph": "B", "horizontal": 10, "vertical": 10}));
    let font = s.font().unwrap();
    let made: Vec<_> = font.glyph("B").unwrap().layers[0]
        .shapes
        .iter()
        .map(|shape| if let Shape::Path(path) = shape { path.info.attrs.fill_color } else { None })
        .collect();
    assert_eq!(made, colors.map(Some));
}
