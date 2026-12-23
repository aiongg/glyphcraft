//! Exported TrueType point numbers (M10.19): `hint.tt.getPointIndexes` names the points the
//! exported `glyf` outline has, through overlap removal.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Path, Shape};
use serde_json::json;
use skrifa::raw::TableProvider;
use skrifa::raw::tables::glyf::Glyph;
use skrifa::{FontRef, GlyphId};

#[test]
fn point_indexes_match_the_exported_outline() {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        let mut g = font.glyph_mut("I")?;
        let layer = g.layer_mut("m01").unwrap();
        // Two overlapping squares: the corner of each inside the other is removed at export.
        layer.shapes = vec![Shape::Path(Path::rect(0.0, 0.0, 200.0, 200.0)), Shape::Path(Path::rect(100.0, 100.0, 300.0, 300.0))];
        Ok(())
    })
    .unwrap();
    let out = s.execute("hint.tt.getPointIndexes", &json!({"glyph": "I"})).unwrap();
    assert_eq!(out["composite"], json!(false));
    let count = usize::try_from(out["count"].as_u64().unwrap()).unwrap();
    assert_eq!(count, 8, "the union of the squares has eight corners: {out}");

    let font = s.font().unwrap().clone();
    let compiled = glyphcraft_compile::compile_ttf(&font, &glyphcraft_compile::Options::default()).unwrap();
    let file = FontRef::new(&compiled.bytes).unwrap();
    let gid = GlyphId::new(u32::try_from(compiled.glyph_order.iter().position(|n| n == "I").unwrap()).unwrap());
    let Some(Glyph::Simple(glyph)) = file.loca(None).unwrap().get_glyf(gid, &file.glyf().unwrap()).unwrap() else { panic!("I is a simple glyph") };
    let points: Vec<_> = glyph.points().collect();
    assert_eq!(points.len(), count);
    let layer = font.glyph("I").unwrap().layer("m01").unwrap().clone();
    let paths: Vec<&Path> = layer.shapes.iter().filter_map(|s| if let Shape::Path(p) = s { Some(p) } else { None }).collect();
    for (pi, path) in paths.iter().enumerate() {
        for (ni, n) in path.nodes.iter().enumerate() {
            let index = usize::try_from(out["paths"][pi][ni].as_u64().unwrap_or_else(|| panic!("node ({pi}, {ni}) has a point"))).unwrap();
            let p = points[index];
            assert!(p.on_curve);
            let within = |lo: f64, hi: f64| n.x > lo && n.x < hi && n.y > lo && n.y < hi;
            let inside = within(0.0, 200.0) || within(100.0, 300.0);
            if inside {
                assert!((p.x, p.y) == (200, 100) || (p.x, p.y) == (100, 200), "a removed node takes the nearest crossing: {p:?}");
            } else {
                assert_eq!((f64::from(p.x), f64::from(p.y)), (n.x, n.y), "node ({pi}, {ni})");
            }
        }
    }
    let refused = s.execute("hint.tt.getPointIndexes", &json!({"glyph": "nope"})).expect_err("unknown glyph");
    assert!(refused.to_string().contains("nope"));
    // A master other than the main one is named by id.
    let out = s.execute("hint.tt.getPointIndexes", &json!({"glyph": "I", "master": "m01"})).unwrap();
    assert_eq!((&out["master"], out["count"].as_u64()), (&json!("m01"), Some(8)), "{out}");
    for bad in [json!({"glyph": "I", "master": "nope"}), json!({"glyph": "I", "master": "m01", "instance": "Regular"})] {
        assert!(s.execute("hint.tt.getPointIndexes", &bad).is_err(), "{bad}");
    }
}

/// The points of `glyph` in the static export of the open font, as (x, y, on-curve).
fn exported(s: &Session, glyph: &str) -> Vec<(i16, i16, bool)> {
    let compiled = glyphcraft_compile::compile_ttf(s.font().unwrap(), &glyphcraft_compile::Options::default()).unwrap();
    let file = FontRef::new(&compiled.bytes).unwrap();
    let gid = GlyphId::new(u32::try_from(compiled.glyph_order.iter().position(|n| n == glyph).unwrap()).unwrap());
    let Some(Glyph::Simple(g)) = file.loca(None).unwrap().get_glyf(gid, &file.glyf().unwrap()).unwrap() else { panic!("{glyph} is a simple glyph") };
    g.points().map(|p| (p.x, p.y, p.on_curve)).collect()
}

/// Text for `hint.tt.setAssembly` names the points by the numbers the command gives, asked for
/// before the glyph has a program or after.
#[test]
fn the_numbers_of_a_glyph_with_its_own_program_are_those_the_export_writes() {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        let square = || vec![Shape::Path(Path::rect(0.0, 0.0, 200.0, 200.0)), Shape::Path(Path::rect(100.0, 100.0, 300.0, 300.0))];
        font.glyph_mut("I")?.layer_mut("m01").unwrap().shapes = square();
        // An open path, which no program can number.
        let mut open = Path::rect(0.0, 0.0, 200.0, 200.0);
        open.closed = false;
        font.glyph_mut("J")?.layer_mut("m01").unwrap().shapes = vec![Shape::Path(open)];
        Ok(())
    })
    .unwrap();
    let ask = |s: &mut Session, params: serde_json::Value| s.execute("hint.tt.getPointIndexes", &params).unwrap();
    let union = ask(&mut s, json!({"glyph": "I"}));
    assert_eq!(union["ownProgram"], json!(false));
    let first = ask(&mut s, json!({"glyph": "I", "ownProgram": true}));
    assert_eq!(first["ownProgram"], json!(true));

    s.execute("hint.tt.setAssembly", &json!({"target": {"glyph": "I"}, "assembly": "SVTCA[0]"})).unwrap();
    assert_eq!(ask(&mut s, json!({"glyph": "I"})), first, "the export writes the nodes now");
    assert_eq!(ask(&mut s, json!({"glyph": "I", "ownProgram": true})), first);
    assert_eq!(ask(&mut s, json!({"glyph": "I", "autohint": true})), union, "an autohinted export leaves the program out");
    let points = exported(&s, "I");
    assert_eq!(first["count"], json!(points.len()));
    let layer = s.font().unwrap().glyph("I").unwrap().layer("m01").unwrap().clone();
    for (pi, shape) in layer.shapes.iter().enumerate() {
        let Shape::Path(path) = shape else { panic!("a path") };
        for (ni, n) in path.nodes.iter().enumerate() {
            let p = points[usize::try_from(first["paths"][pi][ni].as_u64().unwrap()).unwrap()];
            assert_eq!((f64::from(p.0), f64::from(p.1)), (n.x, n.y), "node ({pi}, {ni})");
        }
    }
    // The canvas shows the same numbers.
    let shown = s.execute("hint.displayItems", &json!({"glyph": "I", "kind": "tt"})).unwrap();
    for n in shown["nodes"].as_array().unwrap() {
        let (path, node) = (n["path"].as_u64().unwrap() as usize, n["node"].as_u64().unwrap() as usize);
        assert_eq!(n["point"], first["paths"][path][node], "{n}");
    }

    let refused = s.execute("hint.tt.getPointIndexes", &json!({"glyph": "J", "ownProgram": true})).expect_err("an open path");
    assert!(refused.to_string().contains("closed quadratic paths"), "{refused}");
    assert!(s.execute("hint.tt.getPointIndexes", &json!({"glyph": "I", "ownProgram": true, "autohint": true})).is_err());
}
