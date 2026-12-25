//! The interpolation queries (`interpolation.*`) and the axis mapping commands
//! (`axisMappings.*`) on a two-master font built in code.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::{EngineError, Session};
use glyphcraft_model::{Axis, AxisRule, Font, Glyph, GlyphTable, Instance, Layer, Master, Path, PerAxis, Shape};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// The command's refusal message; panics when it succeeds.
fn refused(s: &mut Session, id: &str, p: Value) -> String {
    match s.execute(id, &p) {
        Err(EngineError::BadParams { message, .. }) => message,
        other => panic!("{id} {p}: expected a refusal, got {other:?}"),
    }
}

fn rect(x0: f64, x1: f64) -> Shape {
    Shape::Path(Path::rect(x0, 0.0, x1, 700.0))
}

fn layer(master: &str, id: &str, width: f64, shapes: Vec<Shape>) -> Layer {
    let mut l = Layer::new(master, width);
    l.id = id.into();
    l.shapes = shapes;
    l
}

fn glyph(name: &str, layers: Vec<Layer>) -> Glyph {
    let mut g = Glyph::new(name);
    g.layers = layers;
    g
}

/// Thin (wght 100) and Black (900). Instances: Regular (400), ExtraBlack (1000, not exported, so
/// it leaves the axis map alone) and the variable font setting VF. Glyphs:
/// - `n`: a rectangle 100 wide in Thin, 300 in Black; advance 500 and 700.
/// - `x`: one rectangle in Thin, two in Black (incompatible).
/// - `i`: compatible masters and an intermediate layer at 500 with two rectangles.
/// - `a`: like `n`, with alternate layers from 600 up, 100 and 280 wide.
fn session() -> Session {
    session_with(Vec::new())
}

fn session_with(extra: Vec<Glyph>) -> Session {
    let mut f = Font::new("Interp Test");
    f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
    let template = f.masters[0].clone();
    f.masters = Arc::new(vec![
        Master { id: "thin".into(), name: "Thin".into(), location: PerAxis::as_read(vec![100.0]), ..template.clone() },
        Master { id: "black".into(), name: "Black".into(), location: PerAxis::as_read(vec![900.0]), ..template },
    ]);
    f.instances = Arc::new(vec![
        Instance { name: "Regular".into(), location: PerAxis::as_read(vec![400.0]), ..Instance::default() },
        Instance { name: "ExtraBlack".into(), location: PerAxis::as_read(vec![1000.0]), exports: false, ..Instance::default() },
        Instance { name: "VF".into(), kind: Some("variable".into()), ..Instance::default() },
    ]);
    let mut intermediate = layer("thin", "i500", 350.0, vec![rect(0.0, 120.0), rect(200.0, 220.0)]);
    intermediate.info.attrs.coordinates = PerAxis::as_read(vec![Some(500.0)]);
    let alternate = |master: &str, id: &str, width: f64, w: f64| {
        let mut l = layer(master, id, width, vec![rect(0.0, w)]);
        l.info.attrs.axis_rules = PerAxis::as_read(vec![AxisRule { min: Some(600.0), max: None }]);
        l
    };
    let mut glyphs = vec![
        glyph("n", vec![layer("thin", "thin", 500.0, vec![rect(0.0, 100.0)]), layer("black", "black", 700.0, vec![rect(0.0, 300.0)])]),
        glyph(
            "x",
            vec![layer("thin", "thin", 500.0, vec![rect(0.0, 100.0)]), layer("black", "black", 700.0, vec![rect(0.0, 300.0), rect(400.0, 450.0)])],
        ),
        glyph("i", vec![layer("thin", "thin", 300.0, vec![rect(0.0, 50.0)]), layer("black", "black", 400.0, vec![rect(0.0, 150.0)]), intermediate]),
        glyph(
            "a",
            vec![
                layer("thin", "thin", 500.0, vec![rect(0.0, 100.0)]),
                layer("black", "black", 700.0, vec![rect(0.0, 300.0)]),
                alternate("thin", "a.alt.thin", 500.0, 100.0),
                alternate("black", "a.alt.black", 700.0, 280.0),
            ],
        ),
    ];
    glyphs.extend(extra);
    f.glyphs = GlyphTable::from_glyphs(glyphs.into_iter().map(Arc::new).collect());
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    s
}

/// The right edge of the first shape of an interpolated layer.
fn first_shape_right(out: &Value) -> f64 {
    out["layer"]["shapes"][0]["path"]["nodes"].as_array().unwrap().iter().map(|n| n["x"].as_f64().unwrap()).fold(f64::MIN, f64::max)
}

fn points(out: &Value) -> Vec<(f64, f64)> {
    out["points"].as_array().unwrap().iter().map(|p| (p["external"].as_f64().unwrap(), p["internal"].as_f64().unwrap())).collect()
}

fn convert(s: &mut Session, value: f64, from: &str, setting: Option<&str>) -> f64 {
    let mut p = json!({"axis": "wght", "value": value, "from": from});
    if let Some(name) = setting {
        p["variableFontSetting"] = json!(name);
    }
    run(s, "axisMappings.convertCoordinate", p)["result"].as_f64().unwrap()
}

#[test]
fn interpolation_interpolate_glyph_between_beyond_and_on_alternates() {
    let mut s = session();
    let regular = run(&mut s, "interpolation.interpolateGlyph", json!({"glyph": "n", "location": {"wght": 400}}));
    assert_eq!(regular["layer"]["width"], 575.0);
    assert_eq!(first_shape_right(&regular), 175.0);
    assert_eq!(regular["placement"], "inside");
    assert_eq!(regular["location"], json!({"wght": 400.0}));

    let beyond = run(&mut s, "interpolation.interpolateGlyph", json!({"glyph": "n", "location": {"wght": 1000}}));
    assert_eq!(beyond["layer"]["width"], 725.0, "beyond the masters the layer extrapolates");
    assert_eq!(beyond["placement"], "outside");

    let empty = run(&mut s, "interpolation.interpolateGlyph", json!({"glyph": "n", "location": {}}));
    assert_eq!(empty["layer"]["width"], 500.0, "a location without the axis is at the origin, Thin");

    let below = run(&mut s, "interpolation.interpolateGlyph", json!({"glyph": "a", "location": {"wght": 400}}));
    assert_eq!(first_shape_right(&below), 175.0, "below 600 the master layers apply");
    let above = run(&mut s, "interpolation.interpolateGlyph", json!({"glyph": "a", "location": {"wght": 700}}));
    assert_eq!(first_shape_right(&above), 235.0, "from 600 up the alternate layers apply");

    let report = refused(&mut s, "interpolation.interpolateGlyph", json!({"glyph": "x", "location": {"wght": 400}}));
    assert!(report.contains("not compatible") && report.contains("1 shape against 2"), "{report}");
    assert!(refused(&mut s, "interpolation.interpolateGlyph", json!({"glyph": "n", "location": {"wdth": 100}})).contains("wdth"));
    assert!(refused(&mut s, "interpolation.interpolateGlyph", json!({"glyph": "nope", "location": {}})).contains("nope"));
    assert!(refused(&mut s, "interpolation.interpolateGlyph", json!({"glyph": "n", "location": {"wght": 1e300}})).contains("not a usable number"));
    assert!(refused(&mut s, "interpolation.interpolateGlyph", json!({"glyph": "n", "location": {"wght": 400}, "model": "other"})).contains("model"));
}

#[test]
fn interpolation_describe_designspace_lists_axes_masters_instances_and_special_layers() {
    let mut s = session();
    let d = run(&mut s, "interpolation.describeDesignspace", json!({}));
    assert_eq!(d["setting"], Value::Null);
    assert_eq!(d["axes"][0]["tag"], "wght");
    assert_eq!(d["axes"][0]["internal"], json!({"minimum": 100.0, "default": 100.0, "maximum": 900.0}), "the origin is the first master");
    assert_eq!(d["origin"], json!({"id": "thin", "name": "Thin"}));
    assert_eq!(d["masters"].as_array().unwrap().len(), 2);
    assert_eq!(d["masters"][1]["location"], json!({"wght": 900.0}));
    let instances = d["instances"].as_array().unwrap();
    assert_eq!(instances.len(), 2, "the variable font setting is listed apart");
    assert_eq!(instances[0]["placement"], "inside");
    assert_eq!(instances[1]["name"], "ExtraBlack");
    assert_eq!(instances[1]["placement"], "extrapolated");
    let range = json!({"minimum": 100.0, "default": 100.0, "maximum": 900.0});
    assert_eq!(d["settings"], json!([{"index": 2, "name": "VF", "axisSubset": {"wght": range}}]));
    assert_eq!(d["intermediateLayers"], json!(["i"]));
    assert_eq!(d["alternateLayers"], json!(["a"]));

    let vf = run(&mut s, "interpolation.describeDesignspace", json!({"variableFontSetting": "VF"}));
    assert_eq!(vf["setting"], json!({"index": 2, "name": "VF"}));
    assert!(refused(&mut s, "interpolation.describeDesignspace", json!({"variableFontSetting": "Regular"})).contains("static instance"));

    run(&mut s, "font.master.setAxisLocation", json!({"masters": ["Black"], "location": {"wght": 100}}));
    let d = run(&mut s, "interpolation.describeDesignspace", json!({}));
    let problems = d["problems"].as_array().unwrap();
    assert!(problems.iter().any(|p| p["code"] == "masters-share-location" && p["masters"] == json!(["thin", "black"])), "{problems:?}");
    assert!(problems.iter().any(|p| p["code"] == "axis-without-range" && p["axis"] == "wght"), "{problems:?}");
}

#[test]
fn interpolation_check_compatibility_reports_the_first_mismatch_per_layer_pair() {
    let mut s = session();
    let all = run(&mut s, "interpolation.checkCompatibility", json!({}));
    assert_eq!(all["checked"], 4);
    assert_eq!(all["masters"], json!(["thin", "black"]), "Regular needs both masters");
    assert_eq!(all["incompatible"], json!(["x", "i"]));
    let x = &all["glyphs"][0];
    assert_eq!(x["glyph"], "x");
    assert_eq!(x["ok"], false);
    assert_eq!(x["mismatches"][0]["kind"], "shapeCount");
    let mut counts = [x["mismatches"][0]["a"].as_u64(), x["mismatches"][0]["b"].as_u64()];
    counts.sort();
    assert_eq!(counts, [Some(1), Some(2)]);

    let masters_only = run(&mut s, "interpolation.checkCompatibility", json!({"includeSpecialLayers": false}));
    assert_eq!(masters_only["incompatible"], json!(["x"]), "without the intermediate layer `i` is compatible");

    let thin = run(&mut s, "interpolation.checkCompatibility", json!({"masters": ["Thin"]}));
    assert_eq!(thin["masters"], json!(["thin"]));
    assert_eq!(thin["incompatible"], json!(["i"]), "the intermediate layer still counts against Thin");

    let n = run(&mut s, "interpolation.checkCompatibility", json!({"glyphs": ["n"], "enforceAll": true}));
    assert_eq!((n["checked"].as_u64(), n["incompatible"].clone(), n["glyphs"].clone()), (Some(1), json!([]), json!([])));
    assert!(refused(&mut s, "interpolation.checkCompatibility", json!({"masters": ["Thin"], "enforceAll": true})).contains("not both"));
}

#[test]
fn interpolation_check_compatibility_reports_swapped_shapes_with_the_order_that_fixes_them() {
    let shape = |y0: f64, w: f64, h: f64| Shape::Path(Path::rect(40.0, y0, 40.0 + w, y0 + h));
    let thin = vec![shape(0.0, 30.0, 500.0), shape(600.0, 30.0, 30.0)];
    let black = vec![shape(600.0, 90.0, 90.0), shape(0.0, 90.0, 500.0)];
    let j = glyph("j", vec![layer("thin", "thin", 200.0, thin), layer("black", "black", 300.0, black)]);
    let mut s = session_with(vec![j]);

    let out = run(&mut s, "interpolation.checkCompatibility", json!({"glyphs": ["j"]}));
    assert_eq!(out["incompatible"], json!([]), "crossing shapes are a warning");
    let crossings = out["glyphs"][0]["crossings"].as_array().unwrap();
    assert_eq!(crossings.len(), 1, "{out}");
    let c = &crossings[0];
    assert_eq!((c["layerA"].as_str(), c["layerB"].as_str()), (Some("thin"), Some("black")));
    assert_eq!((c["shapeA"].as_u64(), c["shapeB"].as_u64(), c["order"].clone()), (Some(0), Some(1), json!([1, 0])));

    run(&mut s, "glyph.setShapeOrder", json!({"glyph": "j", "layer": "black", "order": c["order"]}));
    let fixed = run(&mut s, "interpolation.checkCompatibility", json!({"glyphs": ["j"]}));
    assert_eq!(fixed["glyphs"], json!([]), "{fixed}");
}

/// The start points are those Checks finds, and the steps named with them settle them, also in a path that runs the other
/// way.
#[test]
fn interpolation_check_compatibility_reports_start_points_as_the_audit_does() {
    let thin = || vec![rect(0.0, 100.0)];
    let black = || layer("black", "black", 700.0, vec![rect(0.0, 300.0)]);
    let turned = glyph("t", vec![layer("thin", "thin", 500.0, thin()), black()]);
    let back = glyph("b", vec![layer("thin", "thin", 500.0, thin()), black()]);
    let mut s = session_with(vec![turned, back]);
    let good = s.font().unwrap().glyph("t").unwrap().layers.clone();
    run(&mut s, "path.makeNodeFirst", json!({"glyph": "t", "layer": "black", "point": [0, 2]}));
    run(&mut s, "path.reverseContours", json!({"glyph": "b", "layer": "black", "shapes": [0]}));
    let ask = json!({"glyphs": ["n", "t", "b"], "startPoints": true});

    let plain = run(&mut s, "interpolation.checkCompatibility", json!({"glyphs": ["n", "t", "b"]}));
    assert!(plain["glyphs"].as_array().unwrap().iter().all(|g| g.get("starts").is_none()), "{plain}");
    let out = run(&mut s, "interpolation.checkCompatibility", ask.clone());
    assert_eq!(out["incompatible"], json!([]), "the letters blend");
    let found: Vec<&Value> = out["glyphs"].as_array().unwrap().iter().filter(|g| g["starts"] != json!([])).collect();
    assert_eq!(found.iter().map(|g| g["glyph"].as_str().unwrap()).collect::<Vec<_>>(), ["t", "b"], "{out}");
    assert_eq!(found[0]["starts"], json!([{"layerA": "thin", "layerB": "black", "shape": 0, "node": 2, "reverse": false}]));
    assert_eq!(found[1]["starts"][0]["reverse"], json!(true));

    let audit = run(&mut s, "audit.run", json!({"checks": ["check.variations.wrongStartPoint"], "glyphs": ["n", "t", "b"]}));
    let mut named: Vec<&str> = audit["results"].as_array().unwrap().iter().map(|r| r["location"]["glyph"].as_str().unwrap()).collect();
    named.sort_unstable();
    assert_eq!(named, ["b", "t"], "{audit}");

    let node = found[1]["starts"][0]["node"].clone();
    run(&mut s, "path.makeNodeFirst", json!({"glyph": "t", "layer": "black", "point": [0, 2]}));
    run(&mut s, "path.reverseContours", json!({"glyph": "b", "layer": "black", "shapes": [0]}));
    run(&mut s, "path.makeNodeFirst", json!({"glyph": "b", "layer": "black", "point": [0, node]}));
    let fixed = run(&mut s, "interpolation.checkCompatibility", ask);
    assert!(fixed["glyphs"].as_array().unwrap().iter().all(|g| g["starts"] == json!([])), "{fixed}");
    assert_eq!(s.font().unwrap().glyph("t").unwrap().layers, good);
}

#[test]
fn axis_mappings_add_set_nudge_remove_and_convert() {
    let mut s = session();
    let added = run(&mut s, "axisMappings.addPoint", json!({"axis": "wght", "internal": 500}));
    assert_eq!(points(&added), [(100.0, 100.0), (500.0, 500.0), (900.0, 900.0)], "a point without `external` lies on the current line");
    assert_eq!(added["index"], 1);
    assert_eq!(convert(&mut s, 500.0, "external", None), 500.0, "adding the point changes no location");

    let set = run(&mut s, "axisMappings.setPoint", json!({"axis": "wght", "index": 1, "external": 400}));
    assert_eq!(points(&set), [(100.0, 100.0), (400.0, 500.0), (900.0, 900.0)], "the internal value is kept");
    assert_eq!(convert(&mut s, 400.0, "external", None), 500.0);
    assert_eq!(convert(&mut s, 500.0, "internal", None), 400.0);
    let at = run(&mut s, "interpolation.interpolateGlyph", json!({"glyph": "n", "location": {"wght": 400}, "coordinates": "external"}));
    assert_eq!(at["location"], json!({"wght": 500.0}));
    assert_eq!(at["layer"]["width"], 600.0);

    let nudged = run(&mut s, "axisMappings.nudgePoint", json!({"axis": "wght", "index": 1, "dInternal": 10}));
    assert_eq!(points(&nudged), [(100.0, 100.0), (400.0, 510.0), (900.0, 900.0)]);

    // An edit that breaks the order is refused and changes nothing.
    let before = s.font().unwrap().info.params.clone();
    assert!(refused(&mut s, "axisMappings.setPoint", json!({"axis": "wght", "index": 1, "external": 950})).contains("mapping"));
    assert!(refused(&mut s, "axisMappings.setPoint", json!({"axis": "wght", "index": 1, "internal": 50})).contains("mapping"));
    assert!(refused(&mut s, "axisMappings.nudgePoint", json!({"axis": "wght", "index": 1, "dExternal": -300})).contains("mapping"));
    assert!(refused(&mut s, "axisMappings.removePoint", json!({"axis": "wght", "index": 3})).contains("point"));
    assert!(refused(&mut s, "axisMappings.addPoint", json!({"axis": "wdth", "internal": 3})).contains("wdth"));
    assert_eq!(s.font().unwrap().info.params, before);

    let removed = run(&mut s, "axisMappings.removePoint", json!({"axis": "wght", "index": 1}));
    assert_eq!(points(&removed), [(100.0, 100.0), (900.0, 900.0)]);
    assert_eq!(convert(&mut s, 400.0, "external", None), 400.0);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(convert(&mut s, 400.0, "external", None), 510.0, "each edit is one undo step");
}

#[test]
fn axis_mappings_of_a_variable_font_setting_leave_the_font_alone() {
    let mut s = session();
    let added = run(&mut s, "axisMappings.addPoint", json!({"axis": "wght", "internal": 300, "external": 200, "variableFontSetting": "VF"}));
    assert_eq!(points(&added), [(100.0, 100.0), (200.0, 300.0), (900.0, 900.0)]);
    run(&mut s, "axisMappings.nudgePoint", json!({"axis": "wght", "index": 1, "dExternal": 50, "variableFontSetting": "VF"}));
    assert!(s.font().unwrap().info.params.get("Axis Mappings").is_none(), "the font's mapping is untouched");
    assert_eq!(convert(&mut s, 250.0, "external", Some("VF")), 300.0);
    assert_eq!(convert(&mut s, 250.0, "external", None), 250.0);
    assert!(
        refused(&mut s, "axisMappings.removePoint", json!({"axis": "wght", "index": 0, "variableFontSetting": "Regular"}))
            .contains("static instance")
    );
}

#[test]
fn a_setting_whose_last_mapping_point_goes_does_not_take_the_fonts_mapping_again() {
    let mut s = session();
    run(&mut s, "axisMappings.addPoint", json!({"axis": "wght", "internal": 500, "external": 400}));
    assert_eq!(convert(&mut s, 400.0, "external", Some("VF")), 500.0, "the setting takes the font's mapping");
    let mut left = Vec::new();
    for _ in 0..3 {
        left = points(&run(&mut s, "axisMappings.removePoint", json!({"axis": "wght", "index": 0, "variableFontSetting": "VF"})));
    }
    assert!(left.is_empty(), "{left:?}");
    let now = run(&mut s, "axisMappings.points", json!({"axis": "wght", "variableFontSetting": "VF"}));
    assert_eq!(now["source"], "implied", "{now}");
    assert_eq!(convert(&mut s, 400.0, "external", Some("VF")), 400.0);
    assert_eq!(convert(&mut s, 400.0, "external", None), 500.0, "the font keeps its own");
}
