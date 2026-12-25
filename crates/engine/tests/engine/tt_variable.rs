//! What a variable export does with TrueType instructions: the instructions it drops, as the
//! queries mark them, and the hinted preview of the variable font (`hint.tt.renderPreview`).
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_model::PerAxis;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::plist::{Array, Dict, Number, Value as Plist};
use glyphcraft_engine::model::{Axis, Param, Path, Shape};
use glyphcraft_hinting::{DeltaDir, Direction, NodeRef, TtInstruction, TtKind, TtPoint, ZoneRef, set_tt_instructions};
use serde_json::{Value, json};

fn snap(target: TtPoint) -> TtInstruction {
    TtInstruction::new(TtKind::Snap { zone: ZoneRef::Auto }, Direction::Vertical, target)
}

fn node(path: usize, node: usize) -> TtPoint {
    TtPoint::Node(NodeRef::new(path, node))
}

fn zones(top: i64) -> Param {
    let zone = |position: i64, size: i64| {
        let mut d = Dict::new();
        d.insert("position", Plist::Number(Number::int(position)));
        d.insert("size", Plist::Number(Number::int(size)));
        Plist::Dict(d)
    };
    Param::new("TTFZones", Plist::Array(Array { items: vec![zone(0, -16), zone(top, 16)], ..Default::default() }))
}

/// Masters Regular (`wght` 100, top zone 700) and Bold (200, top zone 760). `I` is a bar as high
/// as its master's top zone, snapped at both ends on Regular. `X` has two crossing bars with an
/// instruction on a crossing, one on a node and a Delta. `I` has an intermediate layer at 150
/// with one of its instructions; `V`'s intermediate layer has its master's instructions and a
/// PostScript hint besides.
fn session() -> Session {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        font.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Default::default() }].into();
        let masters = Arc::make_mut(&mut font.masters);
        masters[0].location = PerAxis::as_read(vec![100.0]);
        let mut bold = masters[0].clone();
        bold.id = "m02".into();
        bold.name = "Bold".into();
        bold.location = PerAxis::as_read(vec![200.0]);
        masters[0].params.0.push(zones(700));
        bold.params.0.push(zones(760));
        masters.push(bold);
        for i in 0..font.glyphs.len() {
            let mut g = font.glyphs.get_mut_at(i).unwrap();
            let name = g.name.clone();
            let mut layer = g.layers[0].clone();
            layer.id = "m02".into();
            layer.master = "m02".into();
            if name == "I" {
                g.layers[0].shapes.push(Shape::Path(Path::rect(100.0, 0.0, 200.0, 700.0)));
                layer.shapes.push(Shape::Path(Path::rect(100.0, 0.0, 200.0, 760.0)));
            }
            if name == "V" {
                g.layers[0].shapes.push(Shape::Path(Path::rect(100.0, 0.0, 200.0, 700.0)));
                layer.shapes.push(Shape::Path(Path::rect(100.0, 0.0, 200.0, 700.0)));
            }
            if name == "X" {
                for l in [&mut g.layers[0], &mut layer] {
                    l.shapes.push(Shape::Path(Path::rect(0.0, 100.0, 300.0, 200.0)));
                    l.shapes.push(Shape::Path(Path::rect(100.0, 0.0, 200.0, 300.0)));
                }
            }
            g.layers.push(layer);
        }
        {
            let mut g = font.glyph_mut("I")?;
            set_tt_instructions(&mut g.layers[0], &[snap(node(0, 0)), snap(node(0, 2))]).unwrap();
            let mut brace = g.layers[0].clone();
            brace.id = "brace".into();
            brace.info.attrs.coordinates = PerAxis::as_read(vec![Some(150.0)]);
            set_tt_instructions(&mut brace, &[snap(node(0, 0))]).unwrap();
            g.layers.push(brace);
        }
        {
            let mut g = font.glyph_mut("V")?;
            set_tt_instructions(&mut g.layers[0], &[snap(node(0, 0))]).unwrap();
            let mut brace = g.layers[0].clone();
            brace.id = "brace".into();
            brace.info.attrs.coordinates = PerAxis::as_read(vec![Some(150.0)]);
            g.layers.push(brace);
        }
        let mut g = font.glyph_mut("X")?;
        let crossing = TtPoint::Intersection { a: NodeRef::new(0, 1), b: NodeRef::new(1, 2) };
        let cells = BTreeMap::from([(glyphcraft_hinting::tt::delta_column_key(&[100.0]), BTreeMap::from([(12u16, DeltaDir::Up)]))]);
        let delta = TtInstruction::new(TtKind::Delta { cells }, Direction::Vertical, node(0, 0));
        set_tt_instructions(&mut g.layers[0], &[snap(crossing), snap(node(1, 2)), delta]).unwrap();
        Ok(())
    })
    .unwrap();
    run(&mut s, "hint.ps.addHorizontalHint", json!({"glyph": "V", "layer": "brace", "origin": 0, "size": 20}));
    s
}

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn drops(s: &mut Session, id: &str, p: Value) -> Vec<Value> {
    let r = run(s, id, p);
    r["instructions"].as_array().unwrap().iter().map(|i| i["variableDrop"].clone()).collect()
}

#[test]
fn the_instructions_marked_as_dropped_are_those_the_variable_export_warns_about() {
    let mut s = session();
    let none = Value::Null;
    for (id, extra) in [("hint.tt.listInstructions", json!({})), ("hint.displayItems", json!({"kind": "tt"}))] {
        let ask = |glyph: &str, layer: &str| {
            let mut p = extra.clone();
            p["glyph"] = json!(glyph);
            p["layer"] = json!(layer);
            p
        };
        assert_eq!(drops(&mut s, id, ask("X", "m01")), [json!("extraNode"), none.clone(), json!("delta")], "{id}");
        assert_eq!(drops(&mut s, id, ask("I", "m01")), [none.clone(), none.clone()], "{id}");
        assert_eq!(drops(&mut s, id, ask("I", "brace")), [json!("intermediateLayer")], "{id}");
        assert_eq!(drops(&mut s, id, ask("V", "brace")), std::slice::from_ref(&none), "{id}: only a PostScript hint differs");
    }

    let out = run(&mut s, "file.exportVariable", json!({"timestamp": 0}));
    let warnings: Vec<&str> = out["fonts"][0]["warnings"].as_array().unwrap().iter().map(|w| w.as_str().unwrap()).collect();
    let count = |part: &str| warnings.iter().filter(|w| w.contains(part)).count();
    assert_eq!(count("`X`: 1 TrueType instruction on extra nodes was"), 1, "{warnings:?}");
    assert_eq!(count("Delta instructions are not written"), 1, "{warnings:?}");
    let layers: Vec<&&str> = warnings.iter().filter(|w| w.contains("intermediate layers of")).collect();
    assert_eq!(layers.len(), 1, "{warnings:?}");
    assert!(layers[0].contains("`I`") && !layers[0].contains("`V`"), "{layers:?}");
}

/// The pixel rows the outline of `I` has points on at 20 PPM, and the result.
fn rows(s: &mut Session, extra: Value) -> (BTreeSet<i64>, Value) {
    let mut p = json!({"glyphs": ["I"], "ppem": 20});
    p.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    let r = run(s, "hint.tt.renderPreview", p);
    let glyph = &r["sizes"][0]["glyphs"][0];
    assert_eq!((&glyph["hinted"], &glyph["instructed"]), (&json!(true), &json!(true)), "{r}");
    let points = glyph["contours"][0].as_array().unwrap();
    (points.iter().map(|q| q[1].as_f64().unwrap().round() as i64).collect(), r)
}

#[test]
fn the_variable_preview_has_the_zone_rows_of_each_master_at_its_location() {
    let mut s = session();
    // 700 units are 14 pixels; 760 are 15.2, which the Bold zone rounds to 15.
    let regular = BTreeSet::from([0, 14]);
    let bold = BTreeSet::from([0, 15]);
    assert_eq!(rows(&mut s, json!({"instance": "m01"})).0, regular);
    assert_eq!(rows(&mut s, json!({"instance": "m02"})).0, bold);
    let (at_default, r) = rows(&mut s, json!({"variable": true}));
    assert_eq!(at_default, regular);
    assert_eq!((&r["variable"], &r["instance"], &r["location"]), (&json!(true), &json!("variable"), &json!({"wght": 100.0})));
    for at in [json!({"variable": true, "location": {"wght": 200}}), json!({"variable": true, "instance": "m02"})] {
        let (got, r) = rows(&mut s, at.clone());
        assert_eq!(got, bold, "{at}: `cvar` moves the zone");
        assert_eq!(r["location"], json!({"wght": 200.0}), "{at}");
    }
    let (clamped, r) = rows(&mut s, json!({"variable": true, "location": {"wght": 900}}));
    assert_eq!(clamped, bold);
    assert!(r["warnings"].as_array().unwrap().iter().any(|w| w.as_str().unwrap().contains("outside the range")), "{r}");

    for bad in [
        json!({"location": {"wght": 200}}),
        json!({"variable": true, "location": {"wdth": 100}}),
        json!({"variable": true, "location": {"wght": "bold"}}),
        json!({"variable": true, "location": [200]}),
        json!({"variable": true, "location": {"wght": 200}, "instance": "m02"}),
        json!({"variable": true, "instance": "Nope"}),
        json!({"variable": "yes"}),
    ] {
        let mut p = bad.clone();
        p["glyphs"] = json!(["I"]);
        p["ppem"] = json!(20);
        assert!(s.execute("hint.tt.renderPreview", &p).is_err(), "{p}");
    }
    let mut still = Session::with_document();
    let e = still.execute("hint.tt.renderPreview", &json!({"glyphs": ["A"], "ppem": 20, "variable": true})).unwrap_err();
    assert!(e.to_string().contains("no axes"), "{e}");
}
