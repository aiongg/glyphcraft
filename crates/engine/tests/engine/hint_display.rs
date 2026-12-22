//! `hint.displayItems` (H3.q.4): the hint layers Edit View draws, as a query in font units.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{AlignmentZone, Path, Shape};
use serde_json::{Value, json};

/// Glyph `I` on master `m01`: bars from (100, 0) to (180, 700) and from (300, 0) to (380, 700),
/// drawn as `Path::rect` draws them (bottom left first, anticlockwise); zones at the baseline and at 700.
fn session() -> Session {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        font.glyph_mut("I")?.layer_mut("m01").unwrap().shapes =
            vec![Shape::Path(Path::rect(100.0, 0.0, 180.0, 700.0)), Shape::Path(Path::rect(300.0, 0.0, 380.0, 700.0))];
        for m in Arc::make_mut(&mut font.masters).iter_mut() {
            m.zones = vec![AlignmentZone { pos: 0.0, size: -10.0 }, AlignmentZone { pos: 700.0, size: 10.0 }];
        }
        Ok(())
    })
    .unwrap();
    s
}

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

#[test]
fn ps_display_items_list_two_stems_and_a_ghost_at_their_spans() {
    let mut s = session();
    run(&mut s, "hint.ps.addVerticalHint", json!({"glyph": "I", "nodes": [[[0, 0], [0, 1]], [[1, 0], [1, 1]]]}));
    run(&mut s, "hint.ps.addHorizontalHint", json!({"glyph": "I", "nodes": [[0, 3]]}));
    let before = s.doc().unwrap().font.clone();
    let r = run(&mut s, "hint.displayItems", json!({"glyph": "I", "kind": "ps"}));
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "a query changes nothing");
    assert_eq!((&r["layer"], &r["kind"]), (&json!("m01"), &json!("ps")));
    let hints = r["hints"].as_array().unwrap();
    assert_eq!(hints.len(), 3);
    let spans: Vec<&Value> = hints.iter().map(|h| &h["span"]).collect();
    assert_eq!(spans, [&json!([100.0, 180.0]), &json!([300.0, 380.0]), &json!([680.0, 700.0])]);
    let bottom = r["bottom"].as_f64().unwrap();
    for (i, h) in hints.iter().enumerate() {
        assert_eq!(h["selection"], json!({"hints": [i]}));
    }
    let stem = &hints[1];
    assert_eq!((&stem["direction"], &stem["kind"]), (&json!("vertical"), &json!("stem")));
    assert_eq!(stem["points"], json!([[1, 0], [1, 1]]), "both ends linked to bar 1's bottom nodes");
    let markers = stem["markers"].as_array().unwrap();
    assert_eq!(markers.len(), 2);
    assert!(markers.iter().all(|m| m["at"][1].as_f64() == Some(bottom) && m["linked"] == json!(true)), "{markers:?}");
    assert_eq!(stem["badge"]["at"], json!([340.0, bottom]));
    assert_eq!(stem["badge"]["side"], "below");
    let ghost = &hints[2];
    assert_eq!((&ghost["direction"], &ghost["kind"]), (&json!("horizontal"), &json!("ghostTop")));
    assert_eq!(ghost["points"], json!([[0, 3]]));
    assert_eq!(ghost["markers"], json!([{"end": "origin", "at": [0.0, 700.0], "linked": true}]));
    assert_eq!(ghost["badge"], json!({"at": [0.0, 700.0], "side": "left", "label": "700", "arrow": "up"}));
}

#[test]
fn tt_display_items_place_badges_at_the_instructed_points_with_their_numbers() {
    let mut s = session();
    run(&mut s, "hint.tt.snapPoint", json!({"glyph": "I", "nodes": [[0, 0]]}));
    run(&mut s, "hint.tt.addStemHint", json!({"glyph": "I", "nodes": [[0, 0], [0, 3]]}));
    let r = run(&mut s, "hint.displayItems", json!({"glyph": "I", "kind": "tt"}));
    assert!(r.get("pixels").is_none(), "no pixels without ppem");
    let numbers = run(&mut s, "hint.tt.getPointIndexes", json!({"glyph": "I"}));
    let nodes = r["nodes"].as_array().unwrap();
    assert_eq!(nodes.len(), 8, "every on-curve node of both bars");
    for n in nodes {
        let (path, node) = (n["path"].as_u64().unwrap() as usize, n["node"].as_u64().unwrap() as usize);
        assert_eq!(n["point"], numbers["paths"][path][node], "{n}");
    }
    assert_eq!(r["pointCount"], numbers["count"]);
    let ins = r["instructions"].as_array().unwrap();
    assert_eq!(ins.len(), 2);
    let snap = &ins[0];
    assert_eq!((&snap["type"], &snap["direction"]), (&json!("snap"), &json!("vertical")));
    assert_eq!(snap["target"], json!([100.0, 0.0]));
    assert_eq!(snap["targetPoint"], numbers["paths"][0][0]);
    assert_eq!(snap["badge"], json!({"at": [100.0, 0.0], "side": "left", "slot": 0}));
    assert_eq!(snap["selection"], json!({"instructions": [0]}));
    let stem = &ins[1];
    assert_eq!(stem["type"], "stem");
    assert_eq!((&stem["target"], &stem["targetNode"]), (&json!([100.0, 700.0]), &json!([0, 3])));
    assert_eq!(stem["references"], json!([[100.0, 0.0]]));
    assert_eq!(stem["badge"]["at"], json!([100.0, 350.0]), "halfway along the arrow from origin to target");
}

#[test]
#[ignore = "cycle 2: no pixel of the hinted 12 ppem bars has full coverage"]
fn tt_display_items_pixel_cells_match_the_render_preview_raster() {
    let mut s = session();
    run(&mut s, "hint.tt.snapPoint", json!({"glyph": "I", "nodes": [[0, 0]]}));
    run(&mut s, "hint.tt.addStemHint", json!({"glyph": "I", "nodes": [[0, 0], [0, 3]]}));
    let r = run(&mut s, "hint.displayItems", json!({"glyph": "I", "kind": "tt", "ppem": 12}));
    let px = &r["pixels"];
    let preview = run(&mut s, "hint.tt.renderPreview", json!({"glyphs": ["I"], "ppem": 12, "output": "bitmap", "instance": "m01"}));
    let g = &preview["sizes"][0]["glyphs"][0];
    let b = &g["bitmap"];
    for key in ["width", "height", "left", "top", "png"] {
        assert_eq!(px[key], b[key], "{key}");
    }
    assert_eq!((&px["ppem"], &px["intent"], &px["instructed"]), (&json!(12), &json!("grayscale"), &g["instructed"]));
    let (w, h) = (px["width"].as_u64().unwrap() as usize, px["height"].as_u64().unwrap() as usize);
    let rows = px["coverage"].as_array().unwrap();
    assert_eq!(rows.len(), h);
    assert!(rows.iter().all(|row| row.as_array().unwrap().len() == w));
    // The bars are 80 units wide, less than a pixel at 12 ppem (83.3 units), and both instructions
    // move points in y only, so no cell is fully covered; the first bar (x 1.2 to 2.16 pixels)
    // covers four fifths of a column.
    let max = rows.iter().flat_map(|row| row.as_array().unwrap()).map(|c| c.as_u64().unwrap()).max().unwrap();
    assert!(max > 128 && max < 255, "{max}");
    let unit = px["unit"].as_f64().unwrap();
    assert_eq!(unit, 1000.0 / 12.0);
    assert_eq!(px["bounds"][3].as_f64().unwrap(), px["top"].as_f64().unwrap() * unit);
}

#[test]
fn hint_display_items_refuse_a_bad_kind_and_pixel_keys_for_ps() {
    let mut s = session();
    for bad in [
        json!({"glyph": "I"}),
        json!({"glyph": "I", "kind": "cff"}),
        json!({"glyph": "I", "kind": "ps", "ppem": 12}),
        json!({"glyph": "I", "kind": "tt", "intent": "cleartype"}),
        json!({"glyph": "I", "kind": "tt", "ppem": 0}),
        json!({"glyph": "I", "kind": "tt", "ppem": 401}),
        json!({"glyph": "nope", "kind": "tt"}),
        json!({"glyph": "I", "kind": "ps", "layer": "nope"}),
    ] {
        let e = s.execute("hint.displayItems", &bad).expect_err(&bad.to_string());
        assert!(!e.to_string().is_empty());
    }
}

#[test]
fn ps_badge_labels_write_numbers_as_fields_do() {
    let mut s = session();
    run(&mut s, "hint.ps.addHorizontalHint", json!({"glyph": "I", "origin": 100.256, "size": 20.5}));
    let r = run(&mut s, "hint.displayItems", json!({"glyph": "I", "kind": "ps"}));
    assert_eq!(r["hints"][0]["badge"]["label"], "100.26 / 20.5", "at most two decimals, no trailing zeros");
}

/// The x values of the points of `contour` (`[x, y, onCurve]` lists).
fn xs(contour: &Value) -> Vec<f64> {
    contour.as_array().unwrap().iter().map(|p| p[0].as_f64().unwrap()).collect()
}

#[test]
fn tt_pixels_carry_the_fitted_outline_and_another_instance_s_unhinted_outline_in_font_units() {
    let mut s = session();
    run(&mut s, "hint.tt.snapPoint", json!({"glyph": "I", "nodes": [[0, 0]]}));
    run(&mut s, "hint.tt.addStemHint", json!({"glyph": "I", "nodes": [[0, 0], [0, 3]]}));
    let r = run(&mut s, "hint.displayItems", json!({"glyph": "I", "kind": "tt", "ppem": 12}));
    let px = &r["pixels"];
    assert_eq!(px["instructed"], true);
    let fitted = px["fitted"].as_array().unwrap();
    assert_eq!(fitted.len(), 2, "both bars: {px}");
    // x is not instructed, so the first bar keeps its edges at 100 and 180 to within a 64th of a pixel.
    assert!(xs(&fitted[0]).iter().all(|x| (x - 100.0).abs() < 1.0 || (x - 180.0).abs() < 1.0), "{:?}", xs(&fitted[0]));
    assert!(px.get("instanceOutline").is_none(), "the layer's own master needs no instance outline");

    let other = run(&mut s, "font.master.add", json!({"name": "Other"}))["master"]["id"].as_str().unwrap().to_string();
    run(&mut s, "path.addRectangle", json!({"glyph": "I", "layer": other, "x": 120, "y": 0, "width": 100, "height": 700}));
    let r = run(&mut s, "hint.displayItems", json!({"glyph": "I", "kind": "tt", "ppem": 12, "instance": other}));
    let outline = r["pixels"]["instanceOutline"].as_array().unwrap();
    assert_eq!(outline.len(), 1, "{}", r["pixels"]);
    assert!(xs(&outline[0]).iter().all(|x| (x - 120.0).abs() < 1.0 || (x - 220.0).abs() < 1.0), "{:?}", xs(&outline[0]));
}
