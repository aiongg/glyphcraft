//! Glyph sources: glyph.setSourceActive and view.showSourceInfluence, on a font built in code.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_model::PerAxis;
use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::interp::Designspace;
use glyphcraft_engine::interp::instance::{InterpOptions, instance_font};
use glyphcraft_engine::interp::sources::{is_inactive, left_out, set_inactive};
use glyphcraft_engine::model::plist::{Dict, Str, Value as Plist};
use glyphcraft_engine::model::sources::start_at;
use glyphcraft_engine::model::{Axis, Component, Font, Glyph, GlyphTable, Instance, Layer, Master, Param, Path, Shape};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

/// The command is refused and the font stays as it was.
fn refused(s: &mut Session, id: &str, p: Value) -> String {
    let before = s.documents()[0].font.clone();
    let message = s.execute(id, &p).expect_err("a refusal").to_string();
    assert!(Arc::ptr_eq(&before, &s.documents()[0].font), "{id}: a refused command changed the font");
    message
}

fn layer(master: &str, id: &str, w: f64) -> Layer {
    let mut l = Layer::new(master, w + 100.0);
    l.id = id.into();
    l.shapes = vec![Shape::Path(Path::rect(0.0, 0.0, w, 700.0))];
    l
}

/// Thin (100), Black (900) and Wide, which `e` lacks; `e` is 100 and 300 wide with an intermediate layer 280 wide at
/// 500, and an instance stands at 500.
fn session() -> Session {
    let mut f = Font::new("Sources");
    f.axes = vec![
        Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() },
        Axis { name: "Width".into(), tag: "wdth".into(), ..Axis::default() },
    ]
    .into();
    let master =
        |id: &str, location: [f64; 2]| Master { id: id.into(), name: id.into(), location: PerAxis::as_read(location.to_vec()), ..Master::default() };
    f.masters = Arc::new(vec![master("thin", [100.0, 100.0]), master("black", [900.0, 100.0]), master("wide", [100.0, 200.0])]);
    f.instances = Arc::new(vec![Instance { name: "Medium".into(), location: PerAxis::as_read(vec![500.0, 100.0]), ..Instance::default() }]);
    let mut brace = layer("thin", "brace", 280.0);
    brace.info.attrs.coordinates = PerAxis::as_read(vec![Some(500.0), None]);
    let mut e = Glyph::new("e");
    e.layers = vec![layer("thin", "thin", 100.0), layer("black", "black", 300.0), brace, layer("thin", "backup", 1.0)];
    f.glyphs = GlyphTable::from_glyphs(vec![Arc::new(e)]);
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    s
}

fn instance_width(s: &Session) -> f64 {
    let f = instance_font(s.font().unwrap(), 0, &InterpOptions::default()).unwrap();
    f.glyph("e").unwrap().layers[0].width
}

fn weights(s: &mut Session, location: Value) -> Vec<(String, f64)> {
    let r = s.query("view.showSourceInfluence", &json!({"glyph": "e", "location": location})).unwrap();
    r["sources"].as_array().unwrap().iter().map(|x| (x["layer"].as_str().unwrap().to_string(), x["weight"].as_f64().unwrap())).collect()
}

#[test]
fn an_inactive_source_leaves_the_instance_and_comes_back_with_undo() {
    let mut s = session();
    assert_eq!(instance_width(&s), 380.0);
    let r = run(&mut s, "glyph.setSourceActive", json!({"glyph": "e", "source": "brace", "active": false}));
    assert_eq!(r["changed"], json!(true));
    assert_eq!(instance_width(&s), 300.0, "halfway between the masters");
    let again = run(&mut s, "glyph.setSourceActive", json!({"glyph": "e", "source": "brace", "active": false}));
    assert_eq!(again["changed"], json!(false));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(instance_width(&s), 380.0, "one undo step");

    refused(&mut s, "glyph.setSourceActive", json!({"glyph": "e", "source": "thin", "active": false}));
    refused(&mut s, "glyph.setSourceActive", json!({"glyph": "e", "source": "backup", "active": false}));
    refused(&mut s, "glyph.setSourceActive", json!({"glyph": "e", "source": "brace"}));
}

/// A place that another drawing took meanwhile is not taken back, and the refusal says which one has it.
#[test]
fn a_source_does_not_come_back_to_a_place_that_is_taken() {
    let mut s = session();
    run(&mut s, "glyph.setSourceActive", json!({"glyph": "e", "source": "brace", "active": false}));
    s.edit("another one there", |font| {
        // What people see as 700 is 500 inside.
        let mut points = Dict::new();
        for (seen, inner) in [("100", "100"), ("700", "500"), ("900", "900")] {
            points.insert(seen, Plist::String(Str::new(inner)));
        }
        let mut maps = Dict::new();
        maps.insert("wght", Plist::Dict(points));
        Arc::make_mut(&mut font.info).params.0.push(Param::new("Axis Mappings", Plist::Dict(maps)));
        let mut e = font.glyph_mut("e")?;
        let mut other = layer("black", "other", 260.0);
        other.info.attrs.coordinates = PerAxis::as_read(vec![Some(500.0), None]);
        e.layers.push(other);
        Ok(())
    })
    .unwrap();
    let why = refused(&mut s, "glyph.setSourceActive", json!({"glyph": "e", "source": "brace", "active": true}));
    assert!(why.contains("black {700") && why.contains("stands at the same place and is used"), "{why}");
}

/// Whether a drawing is used belongs to the master: a version that takes its place, or is made of it, brings nothing of it.
#[test]
fn a_version_takes_the_place_of_a_source_as_it_is_used() {
    let mut s = session();
    let inactive = |s: &Session, name: &str| {
        let font = s.font().unwrap();
        font.glyph("e").unwrap().layers.iter().filter(|l| l.info.name.as_deref() == Some(name) || l.id == name).map(is_inactive).collect::<Vec<_>>()
    };
    run(&mut s, "glyph.setSourceActive", json!({"glyph": "e", "source": "black", "active": false}));
    run(&mut s, "layers.addBackupLayer", json!({"glyphs": ["e"], "master": "black", "name": "kept"}));
    assert_eq!((inactive(&s, "kept"), inactive(&s, "black")), (vec![false], vec![true]));
    let kept = s.font().unwrap().glyph("e").unwrap().layers.iter().find(|l| l.info.name.as_deref() == Some("kept")).unwrap().id.clone();
    run(&mut s, "layers.useAsMaster", json!({"glyphs": ["e"], "layer": kept, "name": "was"}));
    assert_eq!((inactive(&s, "was"), inactive(&s, "black")), (vec![false], vec![true]));
    run(&mut s, "glyph.setSourceActive", json!({"glyph": "e", "source": "brace", "active": false}));
    run(&mut s, "layers.clearIntermediate", json!({"glyph": "e", "layer": "brace"}));
    assert_eq!(inactive(&s, "brace"), [false], "an intermediate layer that becomes a version");
}

/// Each value of an axis with listed values has a master from which its export starts. The drawing there is used whatever its mark
/// says, and cannot be left out.
#[test]
fn each_value_of_a_discrete_axis_keeps_the_drawing_it_starts_from() {
    let mut f = Font::new("Slopes");
    f.axes = vec![
        Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() },
        Axis { name: "Italic".into(), tag: "ital".into(), values: vec![0.0, 1.0], ..Axis::default() },
    ]
    .into();
    let master =
        |id: &str, location: [f64; 2]| Master { id: id.into(), name: id.into(), location: PerAxis::as_read(location.to_vec()), ..Master::default() };
    let all = [("regular", [400.0, 0.0]), ("bold", [700.0, 0.0]), ("boldItalic", [700.0, 1.0]), ("italic", [400.0, 1.0])];
    f.masters = Arc::new(all.map(|(id, at)| master(id, at)).to_vec());
    let mut e = Glyph::new("e");
    e.layers = all.map(|(id, _)| layer(id, id, 100.0)).to_vec();
    f.glyphs = GlyphTable::from_glyphs(vec![Arc::new(e.clone())]);
    for (at, id) in [([500.0, 0.0], "regular"), ([500.0, 1.0], "italic")] {
        let exported = Designspace::for_discrete(&f, &at).unwrap().origin().unwrap().id.clone();
        assert_eq!((exported.as_str(), start_at(&f, &at).unwrap().id.as_str()), (id, id));
    }
    e.layers.iter_mut().for_each(|l| set_inactive(l, true));
    assert_eq!(left_out(&f, &e), ["bold", "boldItalic"]);

    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    for id in ["regular", "italic"] {
        let why = refused(&mut s, "glyph.setSourceActive", json!({"glyph": "e", "source": id, "active": false}));
        assert!(why.contains("starts from this layer"), "{why}");
    }
    run(&mut s, "glyph.setSourceActive", json!({"glyph": "e", "source": "boldItalic", "active": false}));
}

#[test]
fn an_inactive_master_layer_can_be_re_interpolated_from_the_other_sources() {
    let mut s = session();
    run(&mut s, "glyph.setSourceActive", json!({"glyph": "e", "source": "black", "active": false}));
    run(&mut s, "layers.reInterpolate", json!({"glyph": "e", "layer": "black"}));
    let black = s.font().unwrap().glyph("e").unwrap().layers.iter().find(|l| l.id == "black").unwrap().width;
    assert_eq!(black, 560.0, "the intermediate layer's line carried on from Thin");
}

#[test]
fn weights_sum_to_one_and_name_what_is_left_out() {
    let mut s = session();
    for (wght, wdth) in [(100.0, 100.0), (300.0, 100.0), (500.0, 150.0), (700.0, 200.0), (900.0, 100.0)] {
        let w = weights(&mut s, json!({"wght": wght, "wdth": wdth}));
        assert!((w.iter().map(|x| x.1).sum::<f64>() - 1.0).abs() < 1e-9, "{w:?}");
    }
    assert_eq!(weights(&mut s, json!({"wght": 300.0})), [("thin".to_string(), 0.5), ("black".into(), 0.0), ("brace".into(), 0.5)]);
    run(&mut s, "glyph.setSourceActive", json!({"glyph": "e", "source": "brace", "active": false}));
    let r = s.query("view.showSourceInfluence", &json!({"glyph": "e", "location": {"wght": 300.0}})).unwrap();
    assert_eq!(r["missing"], json!([{"master": "wide", "name": "wide"}]));
    let brace = r["sources"].as_array().unwrap().iter().find(|x| x["layer"] == json!("brace")).unwrap();
    assert_eq!((&brace["active"], &brace["weight"], &brace["kind"]), (&json!(false), &json!(0.0), &json!("intermediate")));
    assert!(s.query("view.showSourceInfluence", &json!({"glyph": "e", "location": {"opsz": 1}})).is_err());
}

#[test]
fn glyph_sources_query_weighs_a_location_and_an_instance_and_lists_what_is_missing() {
    let mut s = session();
    let r = s.query("interpolation.glyphSources", &json!({"glyph": "e", "location": {"wght": 300.0}})).unwrap();
    let share =
        |r: &Value, layer: &str| r["sources"].as_array().unwrap().iter().find(|x| x["layer"] == json!(layer)).unwrap()["weight"].as_f64().unwrap();
    assert_eq!((share(&r, "thin"), share(&r, "brace"), share(&r, "black")), (0.5, 0.5, 0.0), "{r}");
    assert_eq!(r["missing"], json!([{"master": "wide", "name": "wide"}]));
    assert_eq!(r["sourceThere"], json!(false));

    // The instance stands where the intermediate layer is: it takes the whole weight.
    let r = s.query("interpolation.glyphSources", &json!({"glyph": "e", "instance": "Medium"})).unwrap();
    assert_eq!((share(&r, "brace"), share(&r, "thin"), share(&r, "black")), (1.0, 0.0, 0.0), "{r}");
    assert_eq!((r["sourceThere"].clone(), r["instance"]["name"].clone()), (json!(true), json!("Medium")));
    let kinds: Vec<(String, bool)> =
        r["sources"].as_array().unwrap().iter().map(|x| (x["layer"].as_str().unwrap().into(), x["deletable"].as_bool().unwrap())).collect();
    assert_eq!(kinds, [("thin".to_string(), false), ("black".into(), false), ("brace".into(), true)]);

    run(&mut s, "glyph.setSourceActive", json!({"glyph": "e", "source": "brace", "active": false}));
    let r = s.query("interpolation.glyphSources", &json!({"glyph": "e", "instance": 0})).unwrap();
    let brace = r["sources"].as_array().unwrap().iter().find(|x| x["layer"] == json!("brace")).unwrap();
    assert_eq!((&brace["active"], &brace["weight"]), (&json!(false), &json!(0.0)));

    assert!(s.query("interpolation.glyphSources", &json!({"glyph": "e", "instance": 0, "location": {"wght": 1}})).is_err());
    assert!(s.query("interpolation.glyphSources", &json!({"glyph": "e", "instance": "Nope"})).is_err());
}

/// The reply of an edit tells where alignment put the component. Where the layer cannot be aligned, as its base has more
/// layers than are read, the edit still stands and is reported as done.
#[test]
fn a_component_is_transformed_on_a_layer_that_cannot_be_aligned() {
    let mut f = Font::new("Many Sources");
    f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
    let master = |id: &str, at: f64| Master { id: id.into(), name: id.into(), location: PerAxis::as_read(vec![at]), ..Master::default() };
    f.masters = Arc::new(vec![master("thin", 100.0), master("black", 900.0)]);
    let at = |mut l: Layer, place: f64| {
        l.info.attrs.coordinates = PerAxis::as_read(vec![Some(place)]);
        l
    };
    let letter = |name: &str, layers: Vec<Layer>| {
        let mut g = Glyph::new(name);
        g.info.category = Some("Letter".into());
        g.layers = layers;
        Arc::new(g)
    };
    let part = |master: &str, id: &str| {
        let mut l = layer(master, id, 100.0);
        l.shapes = vec![Shape::Component(Component::new("e", 0.0, 0.0))];
        l
    };
    let mut layers = vec![layer("thin", "thin", 100.0), layer("black", "black", 300.0)];
    layers.extend((0..63).map(|i| at(layer("thin", &format!("e{i}"), 200.0), 200.0 + f64::from(i))));
    let composite = vec![part("thin", "thin"), part("black", "black"), at(part("thin", "c650"), 650.0)];
    f.glyphs = GlyphTable::from_glyphs(vec![letter("e", layers), letter("c", composite)]);
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    let placed =
        |s: &Session, layer: &str| glyphcraft_engine::components::align::aligned_placement(s.font().unwrap(), &s.glyph_data().unwrap(), "c", layer);
    assert!(placed(&s, "thin").is_ok_and(|p| p.len() == 1) && placed(&s, "c650").is_err());

    let r = run(&mut s, "component.setTransform", json!({"glyph": "c", "layer": "c650", "component": 0, "scaleX": 90}));
    assert!((r["scaleX"].as_f64().unwrap() - 90.0).abs() < 1e-9, "{r}");
    let font = s.font().unwrap();
    let Some(Shape::Component(c)) = font.glyph("c").unwrap().layers[2].shapes.first() else { panic!("the component is gone") };
    assert!((c.affine().as_coeffs()[0] - 0.9).abs() < 1e-9);
}
