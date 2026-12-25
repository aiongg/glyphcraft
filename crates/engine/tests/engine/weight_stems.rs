//! Weights by the thickness of a letter: `interpolation.stems`, `interpolation.evenStems` and `font.instance.setPlaces`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::{EngineError, Session};
use glyphcraft_model::{Axis, Font, Glyph, GlyphTable, Instance, Layer, Master, Path, PerAxis, Shape};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn refused(s: &mut Session, id: &str, p: Value) -> String {
    match s.execute(id, &p) {
        Err(EngineError::BadParams { message, .. }) => message,
        other => panic!("{id} {p}: expected a refusal, got {other:?}"),
    }
}

fn near(v: &Value, wanted: f64) {
    let v = v.as_f64().unwrap_or_else(|| panic!("no number: {v}"));
    assert!((v - wanted).abs() <= 1.0, "{v} is not near {wanted}");
}

/// Thin (100) and Black (900) with styles at 300, 500 and 700. The upright of `l` is 40 and 200 units wide, the bar
/// `one` 40 and 90 units high, `space` is empty.
fn session() -> Session {
    let mut f = Font::new("Stems");
    f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
    let template = f.masters[0].clone();
    f.masters = Arc::new(vec![
        Master { id: "thin".into(), name: "Thin".into(), location: PerAxis::as_read(vec![100.0]), ..template.clone() },
        Master { id: "black".into(), name: "Black".into(), location: PerAxis::as_read(vec![900.0]), ..template },
    ]);
    let style = |name: &str, at: f64| Instance { name: name.into(), location: PerAxis::as_read(vec![at]), ..Instance::default() };
    f.instances = Arc::new(vec![style("Light", 300.0), style("Medium", 500.0), style("Bold", 700.0), style("Black", 900.0)]);
    let glyph = |name: &str, thin: Option<Path>, black: Option<Path>| {
        let mut g = Glyph::new(name);
        for (id, path) in [("thin", thin), ("black", black)] {
            let mut layer = Layer::new(id, 600.0);
            layer.shapes = path.map(Shape::Path).into_iter().collect();
            g.layers.push(layer);
        }
        Arc::new(g)
    };
    f.glyphs = GlyphTable::from_glyphs(vec![
        glyph("l", Some(Path::rect(50.0, 0.0, 90.0, 700.0)), Some(Path::rect(50.0, 0.0, 250.0, 700.0))),
        glyph("one", Some(Path::rect(40.0, 300.0, 960.0, 340.0)), Some(Path::rect(40.0, 300.0, 960.0, 390.0))),
        glyph("space", None, None),
    ]);
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    s
}

fn places(s: &Session) -> Vec<f64> {
    s.font().unwrap().instances.iter().map(|i| i.location.in_order(&s.font().unwrap().axes)[0]).collect()
}

#[test]
fn a_letter_says_how_thick_it_is_and_where_it_has_a_wanted_thickness() {
    let mut s = session();
    let out = run(&mut s, "interpolation.stems", json!({"glyph": "l", "at": [100, 500], "widths": [100, 400]}));
    assert_eq!((&out["strokes"], &out["from"], &out["to"]), (&json!("upright"), &json!(100.0), &json!(900.0)));
    near(&out["stems"][0]["width"], 40.0);
    near(&out["stems"][1]["width"], 120.0);
    near(&out["places"][0]["at"], 400.0);
    near(&out["places"][0]["reached"], 100.0);
    assert_eq!(out["places"][1]["at"], Value::Null, "no weight is that thick");
    let bar = run(&mut s, "interpolation.stems", json!({"glyph": "one", "at": [900]}));
    assert_eq!(bar["strokes"], "lying");
    near(&bar["stems"][0]["width"], 90.0);
    assert!(refused(&mut s, "interpolation.stems", json!({"glyph": "space"})).contains("no strokes"));
    assert!(refused(&mut s, "interpolation.stems", json!({"glyph": "l", "axis": "wdth"})).contains("wdth"));
}

#[test]
fn even_steps_leave_a_style_that_would_cross_one_off_the_line() {
    let mut f = session().font().unwrap().clone();
    f.axes = vec![
        Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() },
        Axis { name: "Width".into(), tag: "wdth".into(), ..Axis::default() },
    ]
    .into();
    let width = f.axes[1].id;
    for master in Arc::make_mut(&mut f.masters) {
        master.location.set(width, 100.0);
    }
    let styles = Arc::make_mut(&mut f.instances);
    for style in styles.iter_mut() {
        style.location.set(width, 100.0);
    }
    styles.push(Instance { name: "Condensed".into(), location: PerAxis::as_read(vec![400.0, 75.0]), ..Instance::default() });
    let mut s = Session::new();
    s.add_document(f, None).unwrap();

    // Medium would go from 500 to 347, past the condensed style at 400.
    let ratio = run(&mut s, "interpolation.evenStems", json!({"glyph": "l", "by": "ratio"}));
    assert_eq!(ratio["steps"][1]["to"], Value::Null, "{ratio}");
    assert_eq!(ratio["moves"].as_array().unwrap().len(), 2, "{ratio}");
    run(&mut s, "font.instance.setPlaces", json!({"axis": "wght", "moves": ratio["moves"]}));
}

/// Light would go from 300 to 199, and the point at 300 with it, past the one at 250.
#[test]
fn even_steps_leave_a_style_whose_point_would_pass_another_of_a_map() {
    let points = [(100.0, 100.0), (300.0, 250.0), (400.0, 300.0), (900.0, 900.0)];
    for of_setting in [false, true] {
        let mut s = session();
        s.edit("a map", |font| {
            let params = glyphcraft_interp::params::set_axis_mappings(&font.info.params, "wght", &points).unwrap();
            if of_setting {
                let setting = Instance { name: "VF".into(), kind: Some("variable".into()), params, ..Instance::default() };
                Arc::make_mut(&mut font.instances).push(setting);
            } else {
                Arc::make_mut(&mut font.info).params = params;
            }
            Ok(())
        })
        .unwrap();
        let ratio = run(&mut s, "interpolation.evenStems", json!({"glyph": "l", "by": "ratio"}));
        assert_eq!(ratio["steps"][0]["to"], Value::Null, "{ratio}");
        assert_eq!(ratio["moves"].as_array().unwrap().len(), 2, "{ratio}");
        let all = json!([{"from": 300, "to": 199}, {"from": 500, "to": 347}, {"from": 700, "to": 569}]);
        assert!(refused(&mut s, "font.instance.setPlaces", json!({"axis": "wght", "moves": all})).contains("rise"));
        run(&mut s, "font.instance.setPlaces", json!({"axis": "wght", "moves": ratio["moves"]}));
    }
}

#[test]
fn even_steps_are_proposed_by_units_and_by_ratio() {
    let mut s = session();
    let even = run(&mut s, "interpolation.evenStems", json!({"glyph": "l", "by": "units"}));
    assert_eq!((even["steps"].as_array().unwrap().len(), &even["moves"]), (3, &json!([])), "they are even already");
    let ratio = run(&mut s, "interpolation.evenStems", json!({"glyph": "l", "by": "ratio"}));
    // 40, 59.8, 89.4, 133.7, 200: each 1.495 times the one before.
    for (step, (width, at)) in ratio["steps"].as_array().unwrap().iter().zip([(59.8, 199.0), (89.4, 347.0), (133.7, 569.0)]) {
        near(&step["wanted"], width);
        near(&step["to"], at);
    }
    assert_eq!(ratio["steps"][1]["names"], json!(["Medium"]));
    assert_eq!(places(&s), [300.0, 500.0, 700.0, 900.0], "a proposal changes nothing");

    let undo = s.active().unwrap().history.undo.len();
    let out = run(&mut s, "font.instance.setPlaces", json!({"axis": "wght", "moves": ratio["moves"]}));
    assert_eq!(out["instances"], json!([0, 1, 2]));
    for (at, wanted) in places(&s).iter().zip([199.0, 347.0, 569.0, 900.0]) {
        near(&json!(at), wanted);
    }
    assert_eq!(s.active().unwrap().history.undo.len(), undo + 1);
}

#[test]
fn a_moved_style_keeps_its_number() {
    let mut s = session();
    s.edit("a map", |font| {
        let points = [(100.0, 100.0), (400.0, 300.0), (500.0, 500.0), (900.0, 900.0)];
        let params = glyphcraft_interp::params::set_axis_mappings(&font.info.params, "wght", &points).unwrap();
        Arc::make_mut(&mut font.info).params = params;
        Ok(())
    })
    .unwrap();
    let out = run(&mut s, "font.instance.setPlaces", json!({"axis": "wght", "moves": [{"from": 300, "to": 250}]}));
    assert_eq!(out["mapping"], json!(true));
    let shown = run(&mut s, "axisMappings.convertCoordinate", json!({"axis": "wght", "value": 250, "from": "internal"}));
    near(&shown["result"], 400.0);
}

#[test]
fn a_style_stays_between_its_neighbours_and_off_the_drawings() {
    let mut s = session();
    let mut set = |moves: Value| refused(&mut s, "font.instance.setPlaces", json!({"axis": "wght", "moves": moves}));
    assert!(set(json!([{"from": 900, "to": 800}])).contains("master"));
    assert!(set(json!([{"from": 300, "to": 600}])).contains("order"));
    assert!(set(json!([{"from": 700, "to": 900}])).contains("order"));
    assert!(set(json!([{"from": 310, "to": 320}])).contains("no static instance"));
    assert!(set(json!([])).contains("1 to"));
    assert_eq!(places(&s), [300.0, 500.0, 700.0, 900.0]);
}
